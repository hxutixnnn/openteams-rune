use std::path::Path;

use serde_json::{Value, json};

use super::{esc, group::same_person, props_json, search::{Hit, load_message}};
use crate::cache::Cache;
use crate::domain::{Message, Person, Session};
use crate::lanes::{control_request, messaging_base};

const ERROR: &str = "Could not read pinned messages.";

#[derive(Default)]
pub struct Pins {
    pub chat: String,
    pub ids: Vec<String>,
    pub actor: Option<String>,
    pub target: Option<Message>,
}

pub fn activity(content: &str, members: &[Person], account: &str) -> Option<(String, bool, Option<u64>)> {
    let data: Value = serde_json::from_str(content).ok()?;
    let pinned = match data["operation"].as_str()? {
        "pinned" => true,
        "unpinned" => false,
        _ => return None,
    };
    let id = data["userId"].as_str().filter(|id| !id.is_empty())?;
    let name = if same_person(id, account) {
        "You".into()
    } else {
        members.iter().find(|p| same_person(&p.id, id) && !p.name.is_empty())
            .map(|p| p.name.clone()).unwrap_or_else(|| id.to_owned())
    };
    let time = data["eventtime"].as_u64().or_else(|| data["eventtime"].as_str()?.parse().ok());
    Some((name, pinned, time))
}

pub fn pinned_time(message: &Message) -> Option<u64> {
    let props: Value = serde_json::from_str(message.properties.as_deref()?).ok()?;
    let pin = props_json(&props["pinned"])?;
    pin["pinnedTime"].as_u64().filter(|t| *t > 0)
}

pub fn sync(session: &Session, chat: &str, cache: &Cache, change: Option<(&str, bool)>, dir: Option<&Path>) -> Result<Pins, String> {
    let token = &session.messaging_token;
    if token.is_empty() || chat.is_empty() { return Err(ERROR.into()); }
    let base = format!("{}/v1/threads/{}", messaging_base(session)?, esc(chat));
    let file = match change {
        None => "thread-pins",
        Some((_, true)) => "before-pin",
        Some((_, false)) => "before-unpin",
    };
    let (status, thread) = control_request(&format!("{base}?view=msnp24Equivalent"), token, "GET", None, dir, file, chat)
        .map_err(|_| ERROR)?;
    if status != 200 || thread["id"] != chat || !thread["properties"].is_object() { return Err(ERROR.into()); }
    let mut items = match thread["properties"].get("pinnedItems") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::String(s)) if s.is_empty() => Vec::new(),
        Some(value) => props_json(value).and_then(|data| data.as_array().cloned()).ok_or(ERROR)?,
    };
    if items.iter().any(|item| item["itemId"].as_str().is_none_or(str::is_empty)) { return Err(ERROR.into()); }
    let mut actor = None;
    if let Some((id, pin)) = change {
        if id.is_empty() { return Err("Select a message.".into()); }
        let selected = |item: &Value| item["itemType"] == "Message" && item["itemId"] == id;
        if items.iter().any(selected) != pin {
            if pin {
                if items.iter().filter(|i| i["itemType"] == "Message").count() >= 10 {
                    return Err("Unpin a message first. Up to 10 messages can be pinned.".into());
                }
                items.insert(0, json!({"itemId":id,"itemType":"Message"}));
                actor = Some("You".to_string());
            } else {
                items.retain(|item| !selected(item));
            }
            let url = format!("{base}/properties?name=pinnedItems");
            let body = json!({"pinnedItems":Value::Array(items.clone()).to_string()});
            let op = if pin { "pin" } else { "unpin" };
            let error = "Teams did not confirm the pinned message change.";
            let (status, _) = control_request(&url, token, "PUT", Some(&body), dir, op, chat).map_err(|_| error)?;
            if !(200..300).contains(&status) { return Err(error.into()); }
        }
    }
    let mut pins = Pins {
        chat: chat.to_owned(),
        ids: items.iter().filter(|item| item["itemType"] == "Message")
            .filter_map(|item| item["itemId"].as_str().map(str::to_owned)).collect(),
        actor,
        target: None,
    };
    if let Some(id) = pins.ids.first() {
        let messages = cache.load_messages(chat);
        let hit = Hit { chat: chat.to_owned(), id: id.clone(), title: String::new(), sender: String::new(), preview: String::new() };
        pins.target = messages.iter().find(|m| &m.id == id).cloned().or_else(|| load_message(session, &hit, dir).ok());
        if let Some(time) = pins.target.as_ref().and_then(pinned_time) && pins.actor.is_none() {
            let members = cache.load_chats().into_iter().find(|c| c.id == chat).map(|c| c.members).unwrap_or_default();
            pins.actor = messages.iter().filter(|m| m.message_type.as_deref() == Some("ThreadActivity/PinnedItemsUpdate"))
                .filter_map(|m| activity(&m.html, &members, &session.account_id))
                .find(|(_, added, at)| *added && *at == Some(time)).map(|(who, _, _)| who);
        }
    }
    Ok(pins)
}
