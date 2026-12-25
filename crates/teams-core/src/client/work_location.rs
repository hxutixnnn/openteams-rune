use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::write_synthetic_outbound;
use crate::domain::Session;

pub const PRESENCE_URL: &str = "https://graph.microsoft.com/v1.0/me/presence";
pub const SET_URL: &str = "https://graph.microsoft.com/v1.0/me/presence/setManualLocation";
pub const CLEAR_URL: &str = "https://graph.microsoft.com/v1.0/me/presence/clearLocation";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WorkLocation {
    Office,
    Remote,
    TimeOff,
}

impl WorkLocation {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "office" => Some(Self::Office),
            "remote" => Some(Self::Remote),
            "timeoff" | "time_off" => Some(Self::TimeOff),
            _ => None,
        }
    }

    pub fn api(self) -> &'static str {
        match self {
            Self::Office => "office",
            Self::Remote => "remote",
            Self::TimeOff => "timeOff",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Office => "Office",
            Self::Remote => "Remote",
            Self::TimeOff => "Time off",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkLocationState {
    pub kind: Option<WorkLocation>,
    pub source: String,
}

impl WorkLocationState {
    pub fn label(&self) -> &'static str {
        self.kind.map_or("Automatic", WorkLocation::label)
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

fn synthetic_delay() {
    if let Some(ms) = std::env::var("OPENTEAMS_RUNE_SYNTHETIC_GRAPH_DELAY_MS").ok().and_then(|value| value.parse::<u64>().ok()) {
        std::thread::sleep(Duration::from_millis(ms));
    }
}

fn fixture(dir: &Path, name: &str) -> Result<Value, String> {
    let body = std::fs::read(dir.join(name)).map_err(|_| format!("Missing {name}"))?;
    serde_json::from_slice(&body).map_err(|_| format!("Invalid {name}"))
}

fn agent() -> ureq::Agent {
    ureq::Agent::new_with_config(ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(20))).build())
}

pub fn fetch(session: &Session, synthetic: Option<&Path>) -> Result<Option<WorkLocationState>, String> {
    if session.graph_token.is_empty() {
        return Err("no graph token".to_string());
    }
    let body = if let Some(dir) = synthetic {
        if !dir.join("graph-presence.json").exists() {
            return Ok(None);
        }
        record("GET", PRESENCE_URL, None, &session.graph_token);
        synthetic_delay();
        let page = fixture(dir, "graph-presence.json")?;
        let status = page["status"].as_u64().unwrap_or(200);
        if !(200..300).contains(&status) {
            return Err(format!("Teams HTTP {status}"));
        }
        page["body"].clone()
    } else {
        let mut response = agent().get(PRESENCE_URL)
            .header("Authorization", format!("Bearer {}", session.graph_token))
            .header("Accept", "application/json")
            .call()
            .map_err(|error| match error {
                ureq::Error::StatusCode(code) => format!("Teams HTTP {code}"),
                other => other.to_string(),
            })?;
        let status = response.status().as_u16() as u64;
        if !(200..300).contains(&status) {
            return Err(format!("Teams HTTP {status}"));
        }
        response.body_mut().with_config().limit(500_000).read_json::<Value>()
            .map_err(|_| "Invalid presence response".to_string())?
    };
    Ok(Some(parse_presence(&body)))
}

fn parse_presence(body: &Value) -> WorkLocationState {
    let location = &body["workLocation"];
    WorkLocationState {
        kind: location["workLocationType"].as_str().and_then(WorkLocation::parse),
        source: location["source"].as_str().unwrap_or_default().trim().to_string(),
    }
}

pub fn set(session: &Session, kind: WorkLocation, synthetic: Option<&Path>) -> Result<(), String> {
    if session.graph_token.is_empty() {
        return Err("no graph token".to_string());
    }
    let body = json!({"workLocationType": kind.api()});
    if let Some(dir) = synthetic {
        record("POST", SET_URL, Some(&body), &session.graph_token);
        synthetic_delay();
        let page = fixture(dir, "graph-work-location-set.json")?;
        let status = page["status"].as_u64().unwrap_or(200);
        return (200..300).contains(&status).then_some(()).ok_or_else(|| format!("Teams HTTP {status}"));
    }
    let response = agent().post(SET_URL)
        .header("Authorization", format!("Bearer {}", session.graph_token))
        .header("Content-Type", "application/json")
        .send_json(body)
        .map_err(|error| match error {
            ureq::Error::StatusCode(code) => format!("Teams HTTP {code}"),
            other => other.to_string(),
        })?;
    let status = response.status().as_u16() as u64;
    (200..300).contains(&status).then_some(()).ok_or_else(|| format!("Teams HTTP {status}"))
}

pub fn clear(session: &Session, synthetic: Option<&Path>) -> Result<(), String> {
    if session.graph_token.is_empty() {
        return Err("no graph token".to_string());
    }
    if let Some(dir) = synthetic {
        record("POST", CLEAR_URL, None, &session.graph_token);
        synthetic_delay();
        let page = fixture(dir, "graph-work-location-clear.json")?;
        let status = page["status"].as_u64().unwrap_or(200);
        return (200..300).contains(&status).then_some(()).ok_or_else(|| format!("Teams HTTP {status}"));
    }
    let response = agent().post(CLEAR_URL)
        .header("Authorization", format!("Bearer {}", session.graph_token))
        .send_empty()
        .map_err(|error| match error {
            ureq::Error::StatusCode(code) => format!("Teams HTTP {code}"),
            other => other.to_string(),
        })?;
    let status = response.status().as_u16() as u64;
    (200..300).contains(&status).then_some(()).ok_or_else(|| format!("Teams HTTP {status}"))
}
