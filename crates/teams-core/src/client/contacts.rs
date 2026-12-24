use std::collections::HashSet;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::write_synthetic_outbound;
use crate::domain::Session;

const CONTACTS_URL: &str = "https://graph.microsoft.com/v1.0/me/contacts?$top=100&$select=id,displayName,emailAddresses,mobilePhone,businessPhones,jobTitle";
const CONTACTS_PREFIX: &str = "https://graph.microsoft.com/v1.0/me/contacts?";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Contact {
    pub id: String,
    pub display_name: String,
    pub email: String,
    pub phones: Vec<String>,
    pub job_title: String,
}

fn parse_contact(value: &Value) -> Option<Contact> {
    let id = value["id"].as_str().filter(|id| !id.is_empty())?;
    let display_name = value["displayName"].as_str().unwrap_or("").trim().to_string();
    if display_name.is_empty() {
        return None;
    }
    let email = value["emailAddresses"]
        .as_array()
        .and_then(|items| items.first())
        .and_then(|item| item["address"].as_str())
        .unwrap_or("")
        .to_string();
    let mut phones = Vec::new();
    if let Some(mobile) = value["mobilePhone"].as_str().filter(|value| !value.is_empty()) {
        phones.push(mobile.to_string());
    }
    if let Some(list) = value["businessPhones"].as_array() {
        for phone in list.iter().filter_map(Value::as_str).filter(|value| !value.is_empty()) {
            if !phones.iter().any(|existing| existing == phone) {
                phones.push(phone.to_string());
            }
        }
    }
    Some(Contact {
        id: id.to_string(),
        display_name,
        email,
        phones,
        job_title: value["jobTitle"].as_str().unwrap_or("").to_string(),
    })
}

fn live_page(session: &Session, url: &str) -> Result<Value, String> {
    let agent = ureq::Agent::new_with_defaults();
    let mut response = agent
        .get(url)
        .header("Authorization", format!("Bearer {}", session.graph_token))
        .header("Accept", "application/json")
        .call()
        .map_err(|error| match error {
            ureq::Error::StatusCode(code) => format!("Contacts HTTP {code}"),
            other => other.to_string(),
        })?;
    let status = response.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(format!("Contacts HTTP {status}"));
    }
    response.body_mut().with_config().limit(2_000_000).read_json().map_err(|_| "Invalid contacts response".to_string())
}

fn synthetic_page(path: &Path, page: usize, url: &str, token: &str) -> Result<Value, String> {
    let body = std::fs::read(path.join(format!("contacts-{page}.json"))).map_err(|_| "Missing contacts fixture".to_string())?;
    let outbound = std::env::var_os("OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND");
    if let Some(outbound) = outbound {
        let record = json!({
            "type": "contacts",
            "method": "GET",
            "url": url,
            "authorization": format!("Bearer {token}"),
        });
        write_synthetic_outbound(&outbound, &record);
    }
    serde_json::from_slice(&body).map_err(|_| "Invalid contacts fixture".to_string())
}

pub fn fetch_contacts(session: &Session, synthetic: Option<&Path>) -> Result<Vec<Contact>, String> {
    if session.graph_token.is_empty() {
        return Err("no graph token".to_string());
    }
    let mut url = CONTACTS_URL.to_string();
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for page in 0..10 {
        let data = match synthetic {
            Some(path) => synthetic_page(path, page, &url, &session.graph_token)?,
            None => live_page(session, &url)?,
        };
        let items = data["value"].as_array().ok_or("Invalid contacts response")?;
        for item in items {
            if let Some(contact) = parse_contact(item) {
                out.push(contact);
            }
        }
        let Some(next) = data["@odata.nextLink"].as_str().filter(|link| !link.is_empty()) else {
            return Ok(out);
        };
        if !next.starts_with(CONTACTS_PREFIX) || !seen.insert(next.to_string()) {
            return Err("Invalid contacts page link".to_string());
        }
        url = next.to_string();
    }
    Err("Too many contacts pages".to_string())
}
