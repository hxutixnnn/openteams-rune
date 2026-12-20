use std::collections::HashSet;
use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};

use super::{directory_base, oid_of, search_correlation, write_synthetic_outbound};
use crate::domain::{Person, Session};

#[derive(Clone)]
pub struct Recipient {
    pub person: Person,
    pub email: String,
}

fn post(url: &str, token: &str, content_type: &str, body: &str) -> Result<ureq::http::Response<ureq::Body>, String> {
    if token.is_empty() {
        return Err("Sign in again to start a chat.".into());
    }
    let agent = ureq::Agent::new_with_config(
        ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(20))).build(),
    );
    agent.post(url)
        .header("Authorization", format!("Bearer {token}"))
        .header("x-ms-client-request-id", search_correlation())
        .header("Accept", "application/json")
        .header("Content-Type", content_type)
        .send(body)
        .map_err(|error| match error {
            ureq::Error::StatusCode(code) => format!("Teams returned HTTP {code}."),
            _ => "Could not reach Teams. Check your connection.".into(),
        })
}

pub(super) fn synthetic_response(dir: &Path, file: &str, request: Value) -> Result<Value, String> {
    let path = std::env::var_os("OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND").ok_or("Missing synthetic outbound path")?;
    write_synthetic_outbound(&path, &request);
    let data = std::fs::read(dir.join(file)).map_err(|e| e.to_string())?;
    serde_json::from_slice(&data).map_err(|e| e.to_string())
}

pub fn search_people(session: &Session, query: &str, synthetic: Option<&Path>) -> Result<Vec<Recipient>, String> {
    search_recipients(session, query, synthetic, Picker::NewChat)
}

pub enum Picker { NewChat, Forward, AddToChat }

pub fn search_recipients(session: &Session, query: &str, synthetic: Option<&Path>, picker: Picker) -> Result<Vec<Recipient>, String> {
    let base = directory_base(session).ok_or("No Teams directory available.")?;
    let (lists, profile) = match picker {
        Picker::NewChat => (true, "skypeTeamsInfo=true&source=newChat"),
        Picker::Forward => (true, "includeChats=true&skypeTeamsInfo=true&source=forwardMessage"),
        Picker::AddToChat => (false, "includeChats=true&skypeTeamsInfo=true&source=addToChat"),
    };
    let url = format!("{base}/beta/users/searchV2?includeDLs={lists}&enableGuest=true&includeBots=true&includeEDUsers=true&{profile}");
    let data = if let Some(dir) = synthetic {
        synthetic_response(dir, "people.json", json!({"type":"people_search","method":"POST","url":url,"body":query}))?
    } else {
        post(&url, &session.directory_token, "application/json;charset=UTF-8", query)?
            .body_mut().with_config().limit(2_000_000).read_json::<Value>()
            .map_err(|_| "Could not read the Teams directory response.")?
    };
    let users = data["value"].as_array().ok_or("Invalid Teams directory response.")?;
    let mut seen = HashSet::from([session.account_id.to_ascii_lowercase()]);
    let needle = query.to_lowercase();
    Ok(users.iter().filter_map(|user| {
        if user["accountEnabled"] == false {
            return None;
        }
        let oid = match user["mri"].as_str().filter(|s| !s.is_empty()) {
            Some(mri) => oid_of(mri.strip_prefix("8:orgid:")?)?,
            None => oid_of(user["objectId"].as_str()?)?,
        };
        let email = user["email"].as_str().filter(|s| !s.is_empty()).or_else(|| user["userPrincipalName"].as_str()).unwrap_or("");
        let name = user["displayName"].as_str().map(str::trim).filter(|s| !s.is_empty()).unwrap_or(email);
        if name.is_empty() || !seen.insert(oid.clone()) {
            return None;
        }
        if synthetic.is_some() && !name.to_lowercase().contains(&needle) && !email.to_lowercase().contains(&needle) {
            return None;
        }
        Some(Recipient { person: Person { id: format!("8:orgid:{oid}"), name: name.to_string() }, email: email.to_string() })
    }).collect())
}

pub fn create_chat(session: &Session, recipients: &[Recipient], synthetic: Option<&Path>) -> Result<String, String> {
    let url = format!("{}/v1/threads", crate::lanes::messaging_base(session)?);
    let mut members = vec![json!({"id":format!("8:orgid:{}",session.account_id),"role":"Admin"})];
    members.extend(recipients.iter().map(|r| json!({"id":r.person.id,"role":"Admin"})));
    let mut properties = json!({"threadType":"chat","chatFilesIndexId":2});
    if recipients.len() == 1 {
        properties["fixedRoster"] = json!(true);
        properties["uniquerosterthread"] = json!(true);
    }
    let body = json!({"members":members,"properties":properties});
    let (status, location) = if let Some(dir) = synthetic {
        let response = synthetic_response(dir, "create-thread.json", json!({"type":"create_chat","method":"POST","url":url,"body":body}))?;
        (response["status"].as_u64().unwrap_or_default(), response["location"].as_str().unwrap_or_default().to_string())
    } else {
        let response = post(&url, &session.messaging_token, "application/json", &body.to_string())?;
        let location = response.headers().get("location").and_then(|v| v.to_str().ok()).unwrap_or_default();
        (u64::from(response.status().as_u16()), location.to_string())
    };
    if status == 207 {
        return Err("Teams could not confirm all recipients. Your message was not sent.".into());
    }
    let path = location.split(['?', '#']).next().unwrap_or_default();
    let id = percent_encoding::percent_decode_str(path.rsplit('/').next().unwrap_or_default())
        .decode_utf8().map_err(|_| "Invalid Teams chat address.")?;
    if status != 201 || !id.starts_with("19:") || id.contains(['/', '\\']) || id.chars().any(char::is_control) {
        return Err("Teams did not return a valid chat address.".into());
    }
    Ok(id.into_owned())
}
