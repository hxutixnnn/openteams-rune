use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use url::Url;

use super::write_synthetic_outbound;
use crate::domain::Session;

const INVITATIONS_URL: &str = "https://graph.microsoft.com/v1.0/invitations";
const REDIRECT_URL: &str = "https://teams.microsoft.com/";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Invitation {
    pub id: String,
    pub redeem_url: String,
    pub email: String,
}

pub fn valid_email(input: &str) -> Result<String, &'static str> {
    let email = input.trim();
    if email.is_empty() || email.len() > 254 || email.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("Enter a valid email address.");
    }
    let (local, domain) = email.split_once('@').ok_or("Enter a valid email address.")?;
    if local.is_empty() || domain.is_empty() || domain.contains('@') || !domain.contains('.')
        || domain.starts_with('.') || domain.ends_with('.') || local.starts_with('.') || local.ends_with('.') {
        return Err("Enter a valid email address.");
    }
    Ok(email.to_string())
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

fn parse_invitation(value: &Value, email: &str) -> Result<Invitation, String> {
    let id = value["id"].as_str().filter(|id| !id.is_empty()).ok_or("Missing invitation ID")?;
    let redeem_url = value["inviteRedeemUrl"].as_str().filter(|url| !url.is_empty()).ok_or("Missing redeem URL")?;
    let parsed = Url::parse(redeem_url).map_err(|_| "Invalid redeem URL")?;
    if parsed.scheme() != "https" || parsed.host_str().is_none() || redeem_url.len() > 2048 || redeem_url.chars().any(char::is_control) {
        return Err("Invalid redeem URL".into());
    }
    let returned_email = value["invitedUserEmailAddress"].as_str().unwrap_or(email).trim();
    Ok(Invitation {
        id: id.to_string(),
        redeem_url: redeem_url.to_string(),
        email: if returned_email.is_empty() { email.to_string() } else { returned_email.to_string() },
    })
}

pub fn invite_guest(session: &Session, email: &str, synthetic: Option<&Path>) -> Result<Invitation, String> {
    let email = valid_email(email).map_err(str::to_string)?;
    if session.graph_token.is_empty() {
        return Err("no graph token".to_string());
    }
    let body = json!({
        "invitedUserEmailAddress": email,
        "inviteRedirectUrl": REDIRECT_URL,
        "sendInvitationMessage": false,
    });
    let value = if let Some(dir) = synthetic {
        record(INVITATIONS_URL, &body, &session.graph_token);
        if let Some(ms) = std::env::var("OPENTEAMS_RUNE_SYNTHETIC_GRAPH_DELAY_MS").ok().and_then(|value| value.parse::<u64>().ok()) {
            std::thread::sleep(Duration::from_millis(ms));
        }
        let raw = std::fs::read(dir.join("graph-invitation.json")).map_err(|_| "Missing graph-invitation.json".to_string())?;
        let page: Value = serde_json::from_slice(&raw).map_err(|_| "Invalid graph-invitation.json".to_string())?;
        let status = page["status"].as_u64().unwrap_or(201);
        if status != 201 {
            return Err(format!("Teams HTTP {status}"));
        }
        page["body"].clone()
    } else {
        let agent = ureq::Agent::new_with_config(ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(20))).build());
        let response = agent.post(INVITATIONS_URL)
            .header("Authorization", format!("Bearer {}", session.graph_token))
            .header("Content-Type", "application/json")
            .send_json(body)
            .map_err(|error| match error {
                ureq::Error::StatusCode(code) => format!("Teams HTTP {code}"),
                other => other.to_string(),
            })?;
        let status = response.status().as_u16() as u64;
        if status != 201 {
            return Err(format!("Teams HTTP {status}"));
        }
        response.into_body().with_config().limit(500_000).read_json::<Value>()
            .map_err(|_| "Invalid invitation response".to_string())?
    };
    parse_invitation(&value, &email)
}
