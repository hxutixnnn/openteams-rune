use std::collections::HashSet;
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{MediaAccess, directory_base, escape_html, media_access, preview::web_url, realtime::{VERSION, uuid},
    skype_credential, synthetic_response};
use crate::domain::Session;

const POLICY: &str = "beta/users/effectivePolicies";
const COMMAND: &str = "beta/commands/com.microsoft.teamspace.inputextension.giphy/execute?version=1.0";
const LIMIT: usize = 27;
const FAILED: &str = "Could not load GIFs.";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Rating { Strict, Moderate, NoRestriction }

impl Rating {
    fn wire(self) -> &'static str {
        match self {
            Self::Strict => "y",
            Self::Moderate => "g",
            Self::NoRestriction => "pg-13",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Policy {
    pub rating: Option<Rating>,
    pub display: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Gif {
    pub src: String,
    pub title: String,
    width: u32,
    height: u32,
    pub rating: Rating,
}

pub struct Item {
    pub gif: Gif,
    pub preview: String,
}

pub fn media(raw: &str) -> bool {
    let Some(url) = web_url(raw) else { return false };
    url.scheme() == "https" && url.port().is_none() && url.fragment().is_none()
        && url.host_str().and_then(|host| host.strip_prefix("media")).and_then(|s| s.strip_suffix(".giphy.com"))
            .is_some_and(|digits| digits.bytes().all(|c| c.is_ascii_digit()))
        && url.path().rsplit_once('.').is_some_and(|(_, ext)| matches!(ext, "gif" | "webp"))
        && media_access(raw) == Ok(MediaAccess::Public)
}

impl Gif {
    pub(super) fn append(&self, html: &mut String) {
        let src = escape_html(&self.src);
        let title = escape_html(&self.title);
        let (width, height) = (self.width, self.height);
        html.push_str(&format!(
            r#"<p><readonly aria-label="{title}" contenteditable="false" itemtype="http://schema.skype.com/Giphy" title="{title}"><img src="{src}" width="{width}" height="{height}" alt="{title}"></readonly></p>"#
        ));
    }
}

fn item(raw: &Value, rating: Rating) -> Option<Item> {
    let src = raw["composeValue"].as_str().filter(|s| media(s))?;
    let fields = raw["fieldValues"].as_array()?;
    let field = |key: &str| fields.iter().find(|e| e["fieldName"] == key)?.get("fieldValue");
    let size = |key| {
        let value = field(key)?;
        value.as_str().and_then(|s| s.parse::<u32>().ok()).or_else(|| u32::try_from(value.as_u64()?).ok())
            .filter(|&n| (1..=8192).contains(&n))
    };
    let title = field("title").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty())
        .unwrap_or("GIF").chars().take(180).collect();
    let preview = field("image").and_then(Value::as_str).filter(|s| media(s)).unwrap_or(src).replace(".gif", ".webp");
    Some(Item {
        gif: Gif { src: src.into(), title, width: size("width")?, height: size("height")?, rating },
        preview,
    })
}

fn post(session: &Session, dir: Option<&Path>, session_id: &str, path: &str, body: Value, reason: &str) -> Result<Value, String> {
    let base = directory_base(session).ok_or(FAILED)?;
    let url = format!("{base}/{path}");
    let mut headers = json!({"x-ms-client-type":"web","x-ms-client-version":VERSION,"x-ms-session-id":session_id,
        "x-ms-request-id":"","x-ms-object-id":"","x-ms-client-caller":"","Content-Type":"application/json;charset=UTF-8"});
    if path == POLICY {
        headers["Accept"] = json!("application/json");
        headers["x-ms-fetch-reason"] = json!(reason);
        headers["X-MS-Migration"] = json!("True");
        headers["X-Ms-Test-User"] = json!("False");
    }
    if let Some(dir) = dir {
        let op = if path == POLICY { "gif_policy" } else if body[0]["value"] == "" { "gif_trending" } else { "gif_search" };
        let response = synthetic_response(dir, &format!("{op}.json"),
            json!({"type":op,"method":"POST","url":url,"headers":headers,"body":body})).map_err(|_| FAILED)?;
        return if response["status"] == 200 || (path == POLICY && response["status"] == 206) {
            Ok(response["body"].clone())
        } else { Err(FAILED.into()) };
    }
    if session.directory_token.is_empty() { return Err(FAILED.into()); }
    let agent = ureq::Agent::new_with_config(ureq::Agent::config_builder()
        .max_redirects(0).timeout_global(Some(Duration::from_secs(12))).build());
    let mut req = agent.post(&url).header("Authorization", format!("Bearer {}", session.directory_token));
    if path == COMMAND {
        let skype = skype_credential(&session.directory_token).map_err(|_| FAILED)?;
        req = req.header("x-skypetoken", skype.token);
    }
    for (name, value) in headers.as_object().unwrap() {
        req = req.header(name.as_str(), value.as_str().unwrap());
    }
    let mut response = req.send(body.to_string()).map_err(|_| FAILED)?;
    let status = response.status().as_u16();
    if status != 200 && !(path == POLICY && status == 206) { return Err(FAILED.into()); }
    response.body_mut().with_config().limit(1_000_000).read_json().map_err(|_| FAILED.into())
}

pub fn policy(session: &Session, dir: Option<&Path>, id: &mut String, startup: bool) -> Result<Policy, String> {
    if id.is_empty() { *id = uuid().ok_or(FAILED)?; }
    let response = post(session, dir, id, POLICY, json!(["teamsMessagingPolicy"]), if startup { "AppStart" } else { "IntervalSync" })?;
    let entry = &response["teamsMessagingPolicy"];
    if entry["resultCode"] == "Error" || !entry["errorType"].is_null() || !entry["value"].is_object() { return Err(FAILED.into()); }
    let value = &entry["value"];
    let display = value.get("allowGiphyDisplay").is_none_or(|v| v == true);
    let rating = (display && value["allowGiphy"] == true).then(|| match value.get("giphyRatingType") {
        None => Rating::Moderate,
        Some(v) if v == "Moderate" => Rating::Moderate,
        Some(v) if v == "NoRestriction" => Rating::NoRestriction,
        _ => Rating::Strict,
    });
    Ok(Policy { rating, display })
}

pub fn search(session: &Session, dir: Option<&Path>, id: &str, rating: Rating, query: &str, locale: &str) -> Result<Vec<Item>, String> {
    let body = json!([{"name":"query","value":query},{"name":"rating","value":rating.wire()},
        {"name":"limit","value":LIMIT.to_string()},{"name":"lang","value":locale}]);
    let data = post(session, dir, id, COMMAND, body, "")?;
    let mut seen = HashSet::new();
    Ok(data["result"].as_array().ok_or(FAILED)?.iter().filter_map(|raw| item(raw, rating))
        .filter(|item| seen.insert(item.gif.src.clone())).take(LIMIT).collect())
}
