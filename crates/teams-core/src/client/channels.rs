use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::json;

use super::*;

const GRAPH_BETA: &str = "https://graph.microsoft.com/beta";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ChannelPost {
    pub id: String,
    pub sender: String,
    pub html: String,
    pub subject: String,
    #[serde(default)]
    pub announcement: bool,
    pub arrival: String,
    pub replies: Vec<ChannelPost>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ChannelFile {
    pub id: String,
    pub name: String,
    pub size: u64,
    pub web_url: String,
}

fn fixture(dir: &Path, op: &str) -> Result<Value, String> {
    let name = format!("graph-{op}.json");
    let body = std::fs::read(dir.join(&name)).map_err(|_| format!("Missing {name}"))?;
    serde_json::from_slice(&body).map_err(|_| format!("Invalid {name}"))
}

fn synthetic_delay() {
    if let Some(ms) = std::env::var("OPENTEAMS_RUNE_SYNTHETIC_GRAPH_DELAY_MS").ok().and_then(|value| value.parse::<u64>().ok()) {
        std::thread::sleep(std::time::Duration::from_millis(ms));
    }
}

fn record(method: &str, url: &str, body: Option<&Value>, token: &str) {
    let path = std::env::var_os("OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND");
    if let Some(path) = path {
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

fn live_request(session: &Session, method: &str, url: &str, body: Option<&Value>) -> Result<Value, String> {
    let agent = ureq::Agent::new_with_config(ureq::Agent::config_builder().timeout_global(Some(std::time::Duration::from_secs(20))).build());
    let auth = format!("Bearer {}", session.graph_token);
    let mut response = match method {
        "GET" => agent.get(url).header("Authorization", &auth).header("Accept", "application/json").call(),
        "DELETE" => agent.delete(url).header("Authorization", &auth).header("Accept", "application/json").call(),
        "POST" => agent.post(url).header("Authorization", &auth).header("Content-Type", "application/json").send_json(body.cloned().unwrap_or(Value::Null)),
        "PATCH" => agent.patch(url).header("Authorization", &auth).header("Content-Type", "application/json").send_json(body.cloned().unwrap_or(Value::Null)),
        _ => return Err("Invalid method".to_string()),
    }
    .map_err(|error| match error {
        ureq::Error::StatusCode(code) => format!("Teams HTTP {code}"),
        other => other.to_string(),
    })?;
    let status = response.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(format!("Teams HTTP {status}"));
    }
    let text = response.body_mut().with_config().limit(2_000_000).read_to_string().map_err(|e| e.to_string())?;
    if text.trim().is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_str(&text).map_err(|_| "Invalid Graph response".to_string())
}

fn graph(session: &Session, method: &str, url: &str, body: Option<&Value>, synthetic: Option<&Path>, op: &str) -> Result<Value, String> {
    if session.graph_token.is_empty() {
        return Err("no graph token".to_string());
    }
    let (status, value) = if let Some(dir) = synthetic {
        record(method, url, body, &session.graph_token);
        synthetic_delay();
        let page = fixture(dir, op)?;
        (page["status"].as_u64().unwrap_or(200), page["body"].clone())
    } else {
        (200, live_request(session, method, url, body)?)
    };
    if !(200..300).contains(&status) {
        return Err(format!("Teams HTTP {status}"));
    }
    Ok(value)
}

fn graph_pages(session: &Session, url: &str, synthetic: Option<&Path>, op: &str) -> Result<Vec<Value>, String> {
    if session.graph_token.is_empty() {
        return Err("no graph token".to_string());
    }
    if let Some(dir) = synthetic {
        let mut pages = Vec::new();
        for index in 0..5 {
            record("GET", url, None, &session.graph_token);
            synthetic_delay();
            let single = dir.join(format!("graph-{op}.json"));
            let path = if index == 0 && single.exists() {
                single
            } else {
                let path = dir.join(format!("graph-{op}-{index}.json"));
                if !path.exists() {
                    if index == 0 {
                        return Err(format!("Missing graph-{op}.json"));
                    }
                    break;
                }
                path
            };
            let body = std::fs::read(&path).map_err(|_| "Missing graph fixture".to_string())?;
            let page: Value = serde_json::from_slice(&body).map_err(|_| "Invalid graph fixture".to_string())?;
            let status = page["status"].as_u64().unwrap_or(200);
            if !(200..300).contains(&status) {
                return Err(format!("Teams HTTP {status}"));
            }
            let value = page["body"].clone();
            let next = value["@odata.nextLink"].as_str().unwrap_or("").to_string();
            pages.push(value);
            if next.is_empty() {
                return Ok(pages);
            }
        }
        return Ok(pages);
    }
    let mut pages = Vec::new();
    let mut next = Some(url.to_string());
    for _ in 0..5 {
        let Some(link) = next.take() else { break };
        let value = live_request(session, "GET", &link, None)?;
        next = value["@odata.nextLink"].as_str().filter(|link| !link.is_empty()).map(str::to_owned);
        pages.push(value);
    }
    Ok(pages)
}

fn parse_channel(value: &Value) -> Option<ChannelRef> {
    let id = s(value, "id").filter(|id| !id.is_empty())?;
    let name = s(value, "displayName").filter(|name| !name.is_empty()).unwrap_or_else(|| id.clone());
    Some(ChannelRef { id, name })
}

pub fn teams_channels(session: &Session, synthetic: Option<&Path>) -> Result<Vec<TeamSection>, String> {
    let pages = graph_pages(session, &format!("{GRAPH_BETA}/me/joinedTeams"), synthetic, "teams")?;
    let mut teams: Vec<(String, String)> = Vec::new();
    for page in pages {
        if let Some(items) = page["value"].as_array() {
            for team in items {
                if let (Some(id), Some(name)) = (s(team, "id"), s(team, "displayName")) {
                    teams.push((id, name));
                }
            }
        }
    }
    let mut out = Vec::new();
    for (team_id, team_name) in teams {
        let url = format!("{GRAPH_BETA}/teams/{}/channels", esc(&team_id));
        let page = graph(session, "GET", &url, None, synthetic, &format!("channels-{team_id}"))?;
        let channels = page["value"].as_array().into_iter().flatten().filter_map(parse_channel).collect();
        out.push(TeamSection { id: team_id, name: team_name, channels });
    }
    Ok(out)
}

fn parse_post(value: &Value, with_replies: bool) -> Option<ChannelPost> {
    let id = s(value, "id").filter(|id| !id.is_empty())?;
    let sender = s(&value["from"]["user"], "displayName")
        .or_else(|| s(&value["from"]["user"], "id"))
        .unwrap_or_default();
    let html = s(&value["body"], "content").unwrap_or_default();
    let subject = s(value, "subject").unwrap_or_default();
    let announcement = value["attachments"].as_array().is_some_and(|items| items.iter().any(|item| {
        item["contentType"].as_str() == Some("application/vnd.microsoft.teams.messaging-announcementBanner")
    }));
    let arrival = s(value, "createdDateTime").unwrap_or_default();
    let replies = if with_replies {
        value["replies"].as_array().into_iter().flatten().filter_map(|reply| parse_post(reply, false)).collect()
    } else {
        Vec::new()
    };
    Some(ChannelPost { id, sender, html, subject, announcement, arrival, replies })
}

pub fn channel_posts(session: &Session, team_id: &str, channel_id: &str, synthetic: Option<&Path>) -> Result<Vec<ChannelPost>, String> {
    let url = format!("{GRAPH_BETA}/teams/{}/channels/{}/messages?$expand=replies", esc(team_id), esc(channel_id));
    let page = graph(session, "GET", &url, None, synthetic, &format!("posts-{channel_id}"))?;
    Ok(page["value"].as_array().into_iter().flatten().filter_map(|post| parse_post(post, true)).collect())
}

fn post_body(html: &str) -> Value {
    json!({"body": {"contentType": "html", "content": html}})
}

pub fn create_post_with(session: &Session, team_id: &str, channel_id: &str, html: &str, subject: &str, announcement: bool, synthetic: Option<&Path>) -> Result<ChannelPost, String> {
    let url = format!("{GRAPH_BETA}/teams/{}/channels/{}/messages", esc(team_id), esc(channel_id));
    let mut body = post_body(html);
    if !subject.is_empty() {
        body["subject"] = json!(subject);
    }
    if announcement {
        let id = &crate::cache::digest_of(&[&session.account_id, team_id, channel_id, html, subject])[..32];
        body["subject"] = json!(subject);
        body["body"]["content"] = json!(format!("<attachment id=\"{id}\"></attachment>{html}"));
        body["attachments"] = json!([{
            "id": id,
            "contentType": "application/vnd.microsoft.teams.messaging-announcementBanner",
            "content": json!({"title": subject}).to_string()
        }]);
    }
    let value = graph(session, "POST", &url, Some(&body), synthetic, "create-post")?;
    parse_post(&value, true).ok_or_else(|| "Missing created post".to_string())
}

pub fn create_reply(session: &Session, team_id: &str, channel_id: &str, message_id: &str, html: &str, synthetic: Option<&Path>) -> Result<ChannelPost, String> {
    let url = format!("{GRAPH_BETA}/teams/{}/channels/{}/messages/{}/replies", esc(team_id), esc(channel_id), esc(message_id));
    let body = post_body(html);
    let value = graph(session, "POST", &url, Some(&body), synthetic, "create-reply")?;
    parse_post(&value, false).ok_or_else(|| "Missing created reply".to_string())
}

pub fn create_team(session: &Session, name: &str, synthetic: Option<&Path>) -> Result<TeamSection, String> {
    let url = format!("{GRAPH_BETA}/teams");
    let body = json!({"displayName": name, "template@odata.bind": "https://graph.microsoft.com/beta/teamsTemplates('standard')"});
    let value = graph(session, "POST", &url, Some(&body), synthetic, "create-team")?;
    let id = s(&value, "id").filter(|id| !id.is_empty()).ok_or("Missing created team".to_string())?;
    let display_name = s(&value, "displayName").unwrap_or_else(|| name.to_string());
    Ok(TeamSection { id, name: display_name, channels: Vec::new() })
}

pub fn create_channel(session: &Session, team_id: &str, name: &str, synthetic: Option<&Path>) -> Result<ChannelRef, String> {
    let url = format!("{GRAPH_BETA}/teams/{}/channels", esc(team_id));
    let body = json!({"displayName": name});
    let value = graph(session, "POST", &url, Some(&body), synthetic, "create-channel")?;
    parse_channel(&value).ok_or_else(|| "Missing created channel".to_string())
}

pub fn rename_channel(session: &Session, team_id: &str, channel_id: &str, name: &str, synthetic: Option<&Path>) -> Result<ChannelRef, String> {
    let url = format!("{GRAPH_BETA}/teams/{}/channels/{}", esc(team_id), esc(channel_id));
    let body = json!({"displayName": name});
    match graph(session, "PATCH", &url, Some(&body), synthetic, "rename-channel") {
        Ok(value) => Ok(parse_channel(&value).unwrap_or_else(|| ChannelRef { id: channel_id.to_string(), name: name.to_string() })),
        Err(error) => Err(error),
    }
}

pub fn delete_channel(session: &Session, team_id: &str, channel_id: &str, synthetic: Option<&Path>) -> Result<(), String> {
    let url = format!("{GRAPH_BETA}/teams/{}/channels/{}", esc(team_id), esc(channel_id));
    graph(session, "DELETE", &url, None, synthetic, "delete-channel").map(|_| ())
}

pub fn channel_files(session: &Session, team_id: &str, channel_id: &str, synthetic: Option<&Path>) -> Result<Vec<ChannelFile>, String> {
    let folder_url = format!("{GRAPH_BETA}/teams/{}/channels/{}/filesFolder", esc(team_id), esc(channel_id));
    let folder = graph(session, "GET", &folder_url, None, synthetic, "files-folder")?;
    let folder_id = s(&folder, "id").filter(|id| !id.is_empty()).ok_or("Missing channel files folder".to_string())?;
    let drive_id = s(&folder["parentReference"], "driveId").or_else(|| s(&folder, "driveId")).ok_or("Missing channel drive".to_string())?;
    let url = format!("{GRAPH_BETA}/drives/{}/items/{}/children", esc(&drive_id), esc(&folder_id));
    let page = graph(session, "GET", &url, None, synthetic, "file-children")?;
    Ok(page["value"].as_array().into_iter().flatten().filter_map(|item| {
        let id = s(item, "id").filter(|id| !id.is_empty())?;
        Some(ChannelFile {
            id,
            name: s(item, "name").unwrap_or_else(|| "Shared file".to_string()),
            size: item["size"].as_u64().unwrap_or(0),
            web_url: s(item, "webUrl").unwrap_or_default(),
        })
    }).collect())
}
