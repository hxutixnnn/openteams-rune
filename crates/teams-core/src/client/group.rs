use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};

use super::{Recipient, create_chat, esc, new_chat::synthetic_response, now_ms, oid_of};
use crate::domain::{Chat, Person, Session};
use crate::lanes::messaging_base;

pub enum History { None, Days(u16), All }

pub enum Change {
    Rename(String),
    Add(Vec<Recipient>, History),
    Remove(Person),
    Leave,
}

pub enum Outcome {
    Renamed(String),
    Added(Vec<Person>),
    Created(String, Vec<Recipient>),
    Removed(Person),
    Left,
}

pub fn same_person(a: &str, b: &str) -> bool {
    a.trim_start_matches("8:orgid:").eq_ignore_ascii_case(b.trim_start_matches("8:orgid:"))
}

fn member_id(id: &str) -> Result<String, String> {
    oid_of(id).map(|oid| format!("8:orgid:{oid}")).ok_or_else(|| "Unsupported Teams member.".into())
}

pub fn update(session: &Session, chat: &Chat, change: Change, dir: Option<&Path>) -> Result<Outcome, String> {
    if !chat.thread_type.eq_ignore_ascii_case("chat") || !chat.id.starts_with("19:") {
        return Err("Select a chat first.".into());
    }
    let direct = chat.id.ends_with("@unq.gbl.spaces");
    let me = format!("8:orgid:{}", session.account_id);
    let current = |id: &str| chat.members.iter().any(|p| same_person(&p.id, id));
    let (path, body, outcome) = match change {
        Change::Add(mut people, history) if !people.is_empty() => {
            if people.iter().any(|r| current(&r.person.id) || same_person(&r.person.id, &me)) {
                return Err("A selected person is already in this chat.".into());
            }
            if direct {
                let peers: Vec<_> = chat.members.iter().filter(|p| !same_person(&p.id, &me)).collect();
                let [peer] = peers[..] else { return Err("Could not identify the other participant.".into()) };
                let person = Person { id: member_id(&peer.id)?, name: peer.name.clone() };
                people.insert(0, Recipient { person, email: String::new() });
                let id = create_chat(session, &people, dir)?;
                if id == chat.id { return Err("Teams did not create a group chat.".into()); }
                return Ok(Outcome::Created(id, people));
            }
            let since = match history {
                History::None => -1,
                History::All => 0,
                History::Days(days @ 1..=999) => now_ms() - i64::from(days) * 86_400_000,
                History::Days(_) => return Err("Enter 1 to 999 days.".into()),
            };
            let members: Vec<_> = people.iter().map(|r| json!({
                "id":r.person.id, "role":"Admin", "shareHistoryTime":since,
            })).collect();
            ("members".to_string(), Some(json!({"members":members})), Outcome::Added(people.into_iter().map(|r| r.person).collect()))
        }
        Change::Rename(name) if !direct => {
            let name = name.trim().to_owned();
            ("properties?name=topic".to_string(), Some(json!({"topic":name})), Outcome::Renamed(name))
        }
        Change::Remove(person) if !direct && current(&person.id) && !same_person(&person.id, &me) => {
            (format!("members/{}", member_id(&person.id)?), None, Outcome::Removed(person))
        }
        Change::Leave if !direct && me.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b':' | b'-')) => {
            (format!("members/{me}"), None, Outcome::Left)
        }
        _ => return Err("This change is not available for this chat.".into()),
    };
    let url = format!("{}/v1/threads/{}/{path}", messaging_base(session)?, esc(&chat.id));
    let mut headers = vec![("X-MS-Migration", "True"), ("X-Ms-Test-User", "False")];
    if body.is_some() { headers.push(("content-type", "application/json")); }
    let error = "Teams could not update this chat.";
    let (status, data) = if let Some(dir) = dir {
        let method = if body.is_some() { "PUT" } else { "DELETE" };
        let mut request = json!({"type":"group_update","method":method,"url":url,
                                 "headers":headers.into_iter().collect::<std::collections::BTreeMap<_,_>>()});
        if let Some(value) = body { request["body"] = value; }
        let response = synthetic_response(dir, "group-update.json", request).map_err(|_| error)?;
        (response["status"].as_u64().unwrap_or_default(), response["body"].clone())
    } else {
        if session.messaging_token.is_empty() { return Err(error.into()); }
        let agent = ureq::Agent::new_with_config(ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(20))).max_redirects(0).build());
        let auth = format!("Bearer {}", session.messaging_token);
        let mut response = if let Some(value) = body {
            let mut put = agent.put(&url).header("Authorization", &auth);
            for (name, value) in headers { put = put.header(name, value); }
            put.send_json(value)
        } else {
            let mut delete = agent.delete(&url).header("Authorization", &auth);
            for (name, value) in headers { delete = delete.header(name, value); }
            delete.call()
        }.map_err(|_| error)?;
        let data = response.body_mut().with_config().limit(1_000_000).read_to_vec().map_err(|_| error)?;
        let value = if data.is_empty() { Value::Null } else { serde_json::from_slice(&data).map_err(|_| error)? };
        (u64::from(response.status().as_u16()), value)
    };
    if !(200..300).contains(&status) || !data["error"].is_null() { return Err(error.into()); }
    if status == 207 || data["multipleStatus"].as_array().is_some_and(|rows| rows.iter()
        .any(|r| !matches!(r["statusCode"].as_u64(), Some(200..=205)))) {
        return Err("Teams could not confirm every change. Check the member list.".into());
    }
    Ok(outcome)
}

pub fn activity(kind: &str, content: &str, members: &[Person], account: &str) -> Option<String> {
    let kind = kind.strip_prefix("ThreadActivity/")?;
    if kind == "PinnedItemsUpdate" {
        let (actor, pinned, _) = super::pins::activity(content, members, account)?;
        let action = if pinned { "pinned" } else { "unpinned" };
        return Some(format!("{actor} {action} a message."));
    }
    if !matches!(kind, "AddMember" | "DeleteMember" | "TopicUpdate") { return None; }
    let doc = roxmltree::Document::parse(content).ok()?;
    let mut initiator = "";
    let mut targets = Vec::new();
    let mut names = HashMap::new();
    let mut id = "";
    let mut topic = "";
    for element in doc.descendants().filter(|e| e.is_element()) {
        let value = element.text().unwrap_or_default().trim();
        if value.is_empty() { continue; }
        match element.tag_name().name() {
            "initiator" => initiator = value,
            "target" => targets.push(value),
            "id" => id = value,
            "friendlyName" if !id.is_empty() => { names.insert(id, value); id = ""; }
            "value" => topic = value,
            _ => {}
        }
    }
    if initiator.is_empty() { return None; }
    let name = |id: &str| {
        if same_person(id, account) { return "You".to_owned(); }
        members.iter().find(|p| same_person(&p.id, id) && !p.name.is_empty()).map(|p| p.name.clone())
            .unwrap_or_else(|| names.get(id).copied().unwrap_or(id).to_owned())
    };
    let who = name(initiator);
    let others = targets.into_iter().filter(|id| *id != initiator).map(name).collect::<Vec<_>>().join(", ");
    Some(match kind {
        "TopicUpdate" if topic.is_empty() => format!("{who} removed the group name."),
        "TopicUpdate" => format!("{who} renamed the group to {topic}."),
        "AddMember" if others.is_empty() => format!("{who} joined the chat."),
        "AddMember" => format!("{who} added {others} to the chat."),
        _ if others.is_empty() => format!("{who} left the chat."),
        _ => format!("{who} removed {others} from the chat."),
    })
}
