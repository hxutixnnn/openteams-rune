use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use url::Url;

use super::{arrival_ms, auth, directory_base, escape_html, iso_time, local_day, media::media_discovery_with,
    new_chat::synthetic_response, now_ms, preview::web_url, realtime::{VERSION, uuid}, skype_credential, token_stale};
use crate::domain::Session;
use crate::html::plain_text;

const PIN: &str = "<pinnednote></pinnednote>";
const UNAVAILABLE: &str = "Could not load your Teams status.";
const REJECTED: &str = "Teams did not confirm the status change.";
const OFFICE_ERROR: &str = "Could not load automatic replies.";

#[derive(Clone, Copy, Default, PartialEq)]
pub enum Expiry {
    #[default]
    Default,
    HalfHour,
    OneHour,
    TwoHours,
    FourHours,
    Today,
    ThisWeek,
    Custom,
}

pub(super) fn timestamp(ms: i64) -> String {
    iso_time(ms / 1000).replace('Z', &format!(".{:03}Z", ms % 1000))
}

pub fn local_input(ms: i64) -> String {
    let Some((day, hours, minutes)) = super::time::local_parts(ms as u64) else { return String::new() };
    format!("{} {hours:02}:{minutes:02}", &iso_time(day * 86400)[..10])
}

fn local_instant(wall: i64) -> Option<i64> {
    let mut ms = wall;
    for _ in 0..3 {
        let (day, hours, minutes) = super::time::local_parts(ms as u64)?;
        let diff = wall / 60000 - (day * 1440 + i64::from(hours * 60 + minutes));
        if diff == 0 { return Some(ms); }
        ms += diff * 60000;
    }
    None
}

pub(super) fn parse_input(value: &str) -> Option<i64> {
    let value = value.trim();
    if value.len() != 16 || !value.is_ascii() { return None; }
    let wall = arrival_ms(&format!("{}:00Z", value.replace(' ', "T")))? as i64;
    let ms = local_instant(wall)?;
    (local_input(ms) == value).then_some(ms)
}

impl Expiry {
    pub fn resolve(self, input: &str) -> Result<Option<String>, String> {
        let now = now_ms();
        let day = local_day(now as u64);
        let ms = match self {
            Self::Default => return Ok(None),
            Self::Custom => parse_input(input),
            Self::Today => local_instant((day + 1) * 86_400_000 - 1),
            Self::ThisWeek => local_instant((day + 6 - (day + 4).rem_euclid(7)) * 86_400_000),
            _ => {
                let minutes = match self {
                    Self::HalfHour => 30, Self::OneHour => 60, Self::TwoHours => 120, Self::FourHours => 240,
                    _ => unreachable!(),
                };
                let wall = parse_wall(now).ok_or("Invalid local time.")?;
                local_instant(wall + minutes * 60000)
            }
        };
        ms.filter(|ms| *ms > now).map(|ms| Some(timestamp(ms))).ok_or_else(|| "Choose a future local date and time.".into())
    }
}

fn parse_wall(ms: i64) -> Option<i64> {
    let (day, hours, minutes) = super::time::local_parts(ms as u64)?;
    Some(day * 86_400_000 + i64::from(hours * 60 + minutes) * 60000 + ms % 60000)
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Office {
    pub status: String,
    pub internal_reply_message: String,
    pub external_reply_message: String,
    pub external_audience: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scheduled_start_date_time: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scheduled_end_date_time: Option<String>,
}

impl Office {
    pub fn schedule(&mut self, message: &str, start: &str, end: &str) -> Result<(), String> {
        let message = message.trim();
        if message.is_empty() || message.contains(['<', '>']) { return Err("Enter a plain text out of office message.".into()); }
        let (Some(a), Some(b)) = (parse_input(start), parse_input(end)) else {
            return Err("Enter local dates as YYYY-MM-DD HH:MM.".into());
        };
        if a >= b || b <= now_ms() { return Err("End must be after start and in the future.".into()); }
        self.status = "scheduled".into();
        self.internal_reply_message = message.to_owned();
        self.scheduled_start_date_time = Some(timestamp(a));
        self.scheduled_end_date_time = Some(timestamp(b));
        Ok(())
    }
}

#[derive(Clone, Default)]
pub struct Presence {
    pub availability: String,
    pub forced: bool,
    pub until: Option<u64>,
    pub message: String,
    pub expiry: Option<u64>,
    pub pinned: bool,
    pub out_of_office: String,
}

impl Presence {
    pub fn note(&self) -> &str {
        if self.expiry.is_some_and(|expiry| expiry > now_ms() as u64) { &self.message } else { "" }
    }
}

pub enum Request {
    Read,
    Set { availability: String, until: Option<String> },
    Reset,
    Note { message: String, pinned: bool, expiry: Option<String> },
    GetOffice,
    SetOffice(Office),
}

pub enum Response {
    People(HashMap<String, Presence>),
    Office(Office),
}

#[derive(Default)]
pub struct Client {
    base: String,
    token: String,
    expires: Option<String>,
    session_id: String,
}

fn presence_route(data: &Value) -> Result<(String, String), String> {
    let gtms = &data["regionGtms"];
    let parse = |value: &Value| -> Option<Url> {
        web_url(value.as_str()?).filter(|u| u.scheme() == "https" && u.port().is_none()
            && u.query().is_none() && u.fragment().is_none())
    };
    let origin = parse(&gtms["unifiedPresence"]).ok_or(UNAVAILABLE)?;
    if !matches!(origin.host_str(), Some("presence.teams.microsoft.com" | "noam.presence.teams.microsoft.com"
        | "emea.presence.teams.microsoft.com" | "apac.presence.teams.microsoft.com" | "noamdf.presence.teams.microsoft.com"))
        || origin.path() != "/" { return Err(UNAVAILABLE.into()); }
    let mut base = origin.to_string();
    if let Some(afd) = parse(&gtms["presenceUPS"]) {
        let host = afd.host_str().ok_or(UNAVAILABLE)?;
        if !(host.ends_with(".asyncgw.teams.microsoft.com") || host == "teams.cloud.microsoft" || host == "teams.microsoft.com")
            || !afd.path().trim_start_matches("/api").starts_with("/ups/") { return Err(UNAVAILABLE.into()); }
        base = afd.to_string();
    }
    Ok((base.trim_end_matches('/').to_owned(), format!("{origin}/.default")))
}

fn status_note(message: &str, pinned: bool, expiry: Option<String>) -> Result<Value, String> {
    let message = message.trim();
    if message.is_empty() { return Ok(json!({"message":""})); }
    let message = format!("<p>{}</p>{}", escape_html(message), if pinned { PIN } else { "" });
    if message.encode_utf16().count() > 2000 { return Err("Shorten your status message.".into()); }
    let expiry = match expiry {
        Some(value) => value,
        None => timestamp(parse_input("9999-12-31 00:00").ok_or("Invalid local time.")?),
    };
    Ok(json!({"message":message, "expiry":expiry}))
}

fn parse_people(rows: &Value, ids: &[String]) -> Result<Response, String> {
    let mut results = HashMap::new();
    for row in rows.as_array().ok_or(UNAVAILABLE)? {
        let Some(id) = row["mri"].as_str() else { continue };
        let p = &row["presence"];
        if !ids.iter().any(|s| s == id) || row["status"] != 20000 || !p.is_object() { continue; }
        let note = &p["note"];
        let raw = note["message"].as_str().unwrap_or_default();
        let calendar = &p["calendarData"];
        let office = if calendar["isOutOfOffice"] == true {
            plain_text(calendar["outOfOfficeNote"].as_str().unwrap_or("Out of office"))
        } else { String::new() };
        results.insert(id.to_owned(), Presence {
            availability: p["availability"].as_str().unwrap_or_default().to_owned(),
            forced: p["forcedAvailability"].is_object(),
            until: p["forcedAvailability"]["expiry"].as_str().and_then(arrival_ms),
            message: plain_text(raw), pinned: raw.contains(PIN),
            expiry: note["expiry"].as_str().and_then(arrival_ms),
            out_of_office: office,
        });
    }
    if !results.contains_key(&ids[0]) { return Err(UNAVAILABLE.into()); }
    Ok(Response::People(results))
}

impl Client {
    fn prepare(&mut self, agent: &ureq::Agent, session: &Session, dir: Option<&Path>) -> Result<(), String> {
        if !self.base.is_empty() && (dir.is_some() || !token_stale(&self.expires)) { return Ok(()); }
        let data = if let Some(dir) = dir {
            synthetic_response(dir, "presence-routes.json", json!({"type":"media_discovery","method":"POST",
                "url":"https://teams.microsoft.com/api/authsvc/v1.0/authz"}))?
        } else {
            media_discovery_with(agent, &session.directory_token).map_err(|_| UNAVAILABLE)?
        };
        let (base, scope) = presence_route(&data)?;
        if dir.is_none() {
            if session.refresh_token.is_empty() { return Err("Sign in again to use presence.".into()); }
            let (token, _, expiry) = auth::exchange_refresh(agent, &session.tenant_id, &session.refresh_token,
                &session.client_id, &scope).map_err(|_| "Sign in again to use presence.")?;
            self.token = token;
            self.expires = expiry;
        }
        self.base = base;
        Ok(())
    }

    pub fn execute(&mut self, session: &Session, dir: Option<&Path>, endpoint: Option<&str>, peers: &[String],
        action: Request) -> Result<Response, String> {
        let agent = ureq::Agent::new_with_config(ureq::Agent::config_builder()
            .max_redirects(0).timeout_global(Some(Duration::from_secs(12))).build());
        if self.session_id.is_empty() { self.session_id = uuid().ok_or(UNAVAILABLE)?; }
        let session_id = &self.session_id;
        let headers = |caller: &str| json!({"x-ms-client-type":"web","x-ms-client-version":VERSION,
            "x-ms-session-id":session_id,"x-ms-request-id":"","x-ms-object-id":"","x-ms-client-caller":caller});
        if matches!(action, Request::GetOffice | Request::SetOffice(_)) {
            let base = directory_base(session).ok_or(OFFICE_ERROR)?;
            let (path, caller, file, body) = match &action {
                Request::SetOffice(office) => ("updateAutomaticRepliesSetting", "set_oof_settings_from_settings",
                    "office-write.json", Some(json!(office))),
                _ => ("automaticRepliesSetting", "general-settings-page-oof-settings", "office.json", None),
            };
            let mut h = headers(caller);
            if body.is_some() { h["Content-Type"] = json!("application/json;charset=UTF-8"); }
            let url = format!("{base}/beta/users/{path}");
            let error = if body.is_some() { REJECTED } else { OFFICE_ERROR };
            let response = if let Some(dir) = dir {
                synthetic(dir, file, if body.is_some() { "POST" } else { "GET" }, &url, h, body.as_ref(), error)?
            } else {
                let skype = skype_credential(&session.directory_token).map_err(|_| error)?;
                h["x-skypetoken"] = json!(skype.token);
                h["Authorization"] = json!(format!("Bearer {}", session.directory_token));
                let mut response = if let Some(body) = body {
                    let mut req = agent.post(&url);
                    for (name, v) in h.as_object().unwrap() { req = req.header(name.as_str(), v.as_str().unwrap()); }
                    req.send(body.to_string())
                } else {
                    let mut req = agent.get(&url);
                    for (name, v) in h.as_object().unwrap() { req = req.header(name.as_str(), v.as_str().unwrap()); }
                    req.call()
                }.map_err(|_| error)?;
                if !response.status().is_success() { return Err(error.into()); }
                if matches!(action, Request::GetOffice) {
                    response.body_mut().with_config().limit(256_000).read_json().map_err(|_| error)?
                } else { Value::Null }
            };
            if let Request::SetOffice(office) = action { return Ok(Response::Office(office)); }
            let value = |key: &str| response[key].as_str().unwrap_or_default().to_owned();
            let status = value("status");
            if !matches!(status.as_str(), "disabled" | "scheduled" | "alwaysEnabled") { return Err(OFFICE_ERROR.into()); }
            return Ok(Response::Office(Office {
                status,
                external_audience: response["externalAudience"].as_str().unwrap_or("none").to_owned(),
                internal_reply_message: plain_text(&value("internalReplyMessage")),
                external_reply_message: plain_text(&value("externalReplyMessage")),
                scheduled_start_date_time: response["scheduledStartDateTime"].as_str().map(str::to_owned),
                scheduled_end_date_time: response["scheduledEndDateTime"].as_str().map(str::to_owned),
            }));
        }
        let mut h = headers("presences");
        self.prepare(&agent, session, dir)?;
        let mut ids = vec![format!("8:orgid:{}", session.account_id)];
        ids.extend(peers.iter().cloned());
        h["x-ms-client-user-agent"] = json!("Teams-V2-Web");
        h["Content-Type"] = json!("application/json");
        if let Some(endpoint) = endpoint { h["x-ms-endpoint-id"] = json!(endpoint); }
        let (path, body) = match action {
            Request::Read => ("", None),
            Request::Set { availability, until } => {
                if !matches!(availability.as_str(), "Available" | "Busy" | "DoNotDisturb" | "BeRightBack" | "Away" | "Offline") {
                    return Err("Choose an availability.".into());
                }
                let mut body = json!({"availability":availability});
                if availability == "Offline" { body["activity"] = json!("OffWork"); }
                if let Some(until) = until { body["desiredExpirationTime"] = json!(until); }
                ("forceavailability/", Some(body))
            }
            Request::Reset => ("forceavailability/", None),
            Request::Note { message, pinned, expiry } => ("publishnote", Some(status_note(&message, pinned, expiry)?)),
            _ => unreachable!(),
        };
        if !path.is_empty() {
            let url = format!("{}/v1/me/{path}", self.base);
            let mut headers = h.clone();
            headers["x-ms-client-caller"] = json!(match path {
                "publishnote" => "set-status-note-worker-resolver:setStatusNote",
                _ if body.is_none() => "setPresence-reset",
                _ => "setPresence",
            });
            headers["x-ms-correlation-id"] = json!(uuid().ok_or(REJECTED)?);
            if let Some(dir) = dir {
                synthetic(dir, "presence-write.json", "PUT", &url, headers, body.as_ref(), REJECTED)?;
            } else {
                let mut req = agent.put(&url).header("Authorization", format!("Bearer {}", self.token));
                for (name, v) in headers.as_object().unwrap() { req = req.header(name.as_str(), v.as_str().unwrap()); }
                let result = if let Some(body) = body { req.send_json(body) } else { req.send_empty() };
                if result.map_err(|_| REJECTED)?.status() != 200 { return Err(REJECTED.into()); }
            }
        }
        let url = format!("{}/v1/presence/getpresence/", self.base);
        let body = Value::Array(ids.iter().map(|id| json!({"mri":id})).collect());
        h["x-ms-correlation-id"] = json!(uuid().ok_or(UNAVAILABLE)?);
        let data = if let Some(dir) = dir {
            let file = if path.is_empty() { "presence.json" } else { "presence-after.json" };
            synthetic(dir, file, "POST", &url, h, Some(&body), UNAVAILABLE)?
        } else {
            let mut req = agent.post(&url).header("Authorization", format!("Bearer {}", self.token));
            for (name, v) in h.as_object().unwrap() { req = req.header(name.as_str(), v.as_str().unwrap()); }
            let mut response = req.send_json(body).map_err(|_| UNAVAILABLE)?;
            if response.status() != 200 { return Err(UNAVAILABLE.into()); }
            response.body_mut().with_config().limit(4_000_000).read_json().map_err(|_| UNAVAILABLE)?
        };
        parse_people(&data, &ids)
    }
}

fn synthetic(dir: &Path, file: &str, method: &str, url: &str, headers: Value, body: Option<&Value>, error: &str) -> Result<Value, String> {
    let mut record = json!({"type":"own_status", "method":method,"url":url,"headers":headers});
    if let Some(value) = body { record["body"] = value.clone(); }
    let mut response = synthetic_response(dir, file, record).map_err(|_| error)?;
    let status = response["status"].as_u64().unwrap_or_default();
    if !(200..300).contains(&status) || (file.starts_with("presence") && status != 200) { return Err(error.into()); }
    Ok(response["body"].take())
}
