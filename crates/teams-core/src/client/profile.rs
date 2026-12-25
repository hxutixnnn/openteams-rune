use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::search::PersonCard;
use super::{oid_of, write_synthetic_outbound};
use crate::domain::{Person, Session};

pub const MAX_PHOTO_BYTES: usize = 4 * 1024 * 1024;
pub const PHOTO_URL: &str = "https://graph.microsoft.com/v1.0/me/photo/$value";
const USER_URL: &str = "https://graph.microsoft.com/v1.0/users/";
const USER_SELECT: &str = "id,displayName,mail,userPrincipalName,jobTitle,department,companyName,officeLocation,businessPhones,mobilePhone";

pub fn user_url(oid: &str) -> String {
    format!("{USER_URL}{oid}?$select={USER_SELECT}")
}

fn synthetic_delay() {
    if let Some(ms) = std::env::var("OPENTEAMS_RUNE_SYNTHETIC_GRAPH_DELAY_MS").ok().and_then(|value| value.parse::<u64>().ok()) {
        std::thread::sleep(Duration::from_millis(ms));
    }
}

fn strings(value: &Value) -> Vec<String> {
    let mut out = Vec::new();
    let Some(items) = value.as_array() else { return out };
    for item in items.iter().filter_map(Value::as_str).map(str::trim).filter(|value| !value.is_empty()) {
        if !out.iter().any(|existing| existing == item) {
            out.push(item.to_string());
        }
    }
    out
}

fn parse_user(oid: &str, value: &Value) -> Option<PersonCard> {
    let returned = value["id"].as_str().and_then(oid_of)?;
    if returned != oid {
        return None;
    }
    let name = value["displayName"].as_str().map(str::trim).filter(|name| !name.is_empty())?;
    let email = value["mail"].as_str().or_else(|| value["userPrincipalName"].as_str()).unwrap_or("").trim().to_string();
    let mut phones = strings(&value["businessPhones"]);
    if let Some(mobile) = value["mobilePhone"].as_str().map(str::trim).filter(|value| !value.is_empty())
        && !phones.iter().any(|existing| existing == mobile) {
        phones.push(mobile.to_string());
    }
    Some(PersonCard {
        person: Person { id: format!("8:orgid:{oid}"), name: name.to_string() },
        email,
        job_title: value["jobTitle"].as_str().unwrap_or("").trim().to_string(),
        department: value["department"].as_str().unwrap_or("").trim().to_string(),
        company: value["companyName"].as_str().unwrap_or("").trim().to_string(),
        office: value["officeLocation"].as_str().unwrap_or("").trim().to_string(),
        phones,
    })
}

pub fn fetch_user(session: &Session, person_id: &str, synthetic: Option<&Path>) -> Result<Option<PersonCard>, String> {
    let Some(oid) = oid_of(person_id) else { return Ok(None) };
    if session.graph_token.is_empty() {
        return Ok(None);
    }
    let url = user_url(&oid);
    let (status, body) = if let Some(dir) = synthetic {
        let path = dir.join("profile-user.json");
        if !path.exists() {
            return Ok(None);
        }
        if let Some(outbound) = std::env::var_os("OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND") {
            write_synthetic_outbound(&outbound, &json!({
                "type": "graph",
                "method": "GET",
                "url": url,
                "authorization": format!("Bearer {}", session.graph_token),
            }));
        }
        synthetic_delay();
        let data = std::fs::read(&path).map_err(|_| "Missing graph-profile-user.json".to_string())?;
        let fixture: Value = serde_json::from_slice(&data).map_err(|_| "Invalid graph-profile-user.json".to_string())?;
        (fixture["status"].as_u64().unwrap_or(200), fixture["body"].clone())
    } else {
        let agent = ureq::Agent::new_with_config(ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(20))).build());
        let response = match agent.get(&url)
            .header("Authorization", format!("Bearer {}", session.graph_token))
            .header("Accept", "application/json")
            .call() {
            Ok(response) => response,
            Err(ureq::Error::StatusCode(_)) => return Ok(None),
            Err(error) => return Err(error.to_string()),
        };
        let status = response.status().as_u16() as u64;
        if !(200..300).contains(&status) {
            return Ok(None);
        }
        let body = response.into_body().with_config().limit(1_000_000).read_json::<Value>()
            .map_err(|_| "Invalid profile response.".to_string())?;
        (status, body)
    };
    if !(200..300).contains(&status) {
        return Ok(None);
    }
    Ok(parse_user(&oid, &body))
}


pub fn photo_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        Some("image/jpeg")
    } else {
        None
    }
}

pub fn update_photo(session: &Session, bytes: &[u8], synthetic: Option<&Path>) -> Result<(), String> {
    if bytes.is_empty() || bytes.len() > MAX_PHOTO_BYTES {
        return Err("Choose an image up to 4 MB.".to_string());
    }
    let mime = photo_mime(bytes).ok_or("Choose a PNG or JPEG image.")?;
    if session.graph_token.is_empty() {
        return Err("no graph token".to_string());
    }
    if let Some(dir) = synthetic {
        let outbound = std::env::var_os("OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND");
        if let Some(path) = outbound {
            let record = json!({
                "type": "profile_photo",
                "method": "PUT",
                "url": PHOTO_URL,
                "contentType": mime,
                "bytes": bytes.len(),
                "sha256": format!("{:x}", Sha256::digest(bytes)),
                "authorization": format!("Bearer {}", session.graph_token),
            });
            write_synthetic_outbound(&path, &record);
        }
        if let Ok(body) = std::fs::read(dir.join("profile-photo.json")) {
            let response: serde_json::Value = serde_json::from_slice(&body).map_err(|_| "Invalid profile photo fixture".to_string())?;
            let status = response["status"].as_u64().unwrap_or(200);
            if !(200..300).contains(&status) {
                return Err(format!("Profile photo failed (HTTP {status})"));
            }
        }
        return Ok(());
    }
    let agent = ureq::Agent::new_with_config(ureq::Agent::config_builder().timeout_global(Some(std::time::Duration::from_secs(30))).build());
    let response = agent
        .put(PHOTO_URL)
        .header("Authorization", format!("Bearer {}", session.graph_token))
        .header("Content-Type", mime)
        .send(bytes)
        .map_err(|error| match error {
            ureq::Error::StatusCode(code) => format!("Profile photo failed (HTTP {code})"),
            other => other.to_string(),
        })?;
    let status = response.status().as_u16();
    if (200..300).contains(&status) {
        Ok(())
    } else {
        Err(format!("Profile photo failed (HTTP {status})"))
    }
}
