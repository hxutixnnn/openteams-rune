use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use url::Url;

use super::write_synthetic_outbound;
use crate::domain::Session;

const BASE: &str = "https://graph.microsoft.com/v1.0";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Meeting {
    pub id: String,
    pub subject: String,
    pub join_web_url: String,
}

fn iso_utc(ms: u64) -> String {
    let secs = (ms / 1000) as i64;
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (hour, minute, second) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { year + 1 } else { year };
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

fn record(url: &str, body: &Value, token: &str) {
    if let Some(path) = std::env::var_os("OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND") {
        write_synthetic_outbound(&path, &json!({
            "type": "graph",
            "method": "POST",
            "url": url,
            "authorization": format!("Bearer {token}"),
            "body": body,
        }));
    }
}

fn synthetic_delay() {
    if let Some(ms) = std::env::var("OPENTEAMS_RUNE_SYNTHETIC_GRAPH_DELAY_MS").ok().and_then(|value| value.parse::<u64>().ok()) {
        std::thread::sleep(Duration::from_millis(ms));
    }
}

fn parse_meeting(value: &Value, subject: &str) -> Result<Meeting, String> {
    let id = value["id"].as_str().map(str::trim).filter(|id| !id.is_empty()).ok_or("Missing meeting ID")?;
    let join_web_url = value["joinWebUrl"].as_str().map(str::trim).filter(|url| !url.is_empty()).ok_or("Missing meeting link")?;
    if join_web_url.len() > 2048 || join_web_url.chars().any(char::is_control) {
        return Err("Invalid meeting link".into());
    }
    let parsed = Url::parse(join_web_url).map_err(|_| "Invalid meeting link")?;
    if parsed.scheme() != "https" {
        return Err("Invalid meeting link".into());
    }
    let host = parsed.host_str().unwrap_or("");
    if host != "teams.microsoft.com" && host != "teams.cloud.microsoft" {
        return Err("Invalid meeting link".into());
    }
    let returned = value["subject"].as_str().map(str::trim).filter(|name| !name.is_empty()).unwrap_or(subject);
    Ok(Meeting { id: id.to_string(), subject: returned.to_string(), join_web_url: join_web_url.to_string() })
}

pub fn create_meeting(session: &Session, subject: &str, start_ms: u64, minutes: u32, synthetic: Option<&Path>) -> Result<Meeting, String> {
    let subject = subject.trim();
    if subject.is_empty() || subject.len() > 250 || subject.chars().any(char::is_control) {
        return Err("Enter a meeting subject.".to_string());
    }
    if !(1..=480).contains(&minutes) {
        return Err("Choose a meeting length up to 8 hours.".to_string());
    }
    if session.graph_token.is_empty() {
        return Err("no graph token".to_string());
    }
    let body = json!({
        "startDateTime": iso_utc(start_ms),
        "endDateTime": iso_utc(start_ms.saturating_add(u64::from(minutes) * 60_000)),
        "subject": subject,
    });
    let url = format!("{BASE}/me/onlineMeetings");
    let value = if let Some(dir) = synthetic {
        record(&url, &body, &session.graph_token);
        synthetic_delay();
        let raw = std::fs::read(dir.join("graph-online-meeting.json")).map_err(|_| "Missing graph-online-meeting.json".to_string())?;
        let page: Value = serde_json::from_slice(&raw).map_err(|_| "Invalid graph-online-meeting.json".to_string())?;
        let status = page["status"].as_u64().unwrap_or(201);
        if status != 201 {
            return Err(format!("Teams HTTP {status}"));
        }
        page["body"].clone()
    } else {
        let agent = ureq::Agent::new_with_config(ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(20))).build());
        let response = agent.post(&url)
            .header("Authorization", format!("Bearer {}", session.graph_token))
            .header("Content-Type", "application/json")
            .header("Accept", "application/json")
            .send_json(body)
            .map_err(|error| match error {
                ureq::Error::StatusCode(code) => format!("Teams HTTP {code}"),
                other => other.to_string(),
            })?;
        let status = u16::from(response.status());
        if status != 201 {
            return Err(format!("Teams HTTP {status}"));
        }
        response.into_body().with_config().limit(2_000_000).read_json::<Value>()
            .map_err(|_| "Invalid meeting response".to_string())?
    };
    parse_meeting(&value, subject)
}
