use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};

use super::new_chat::synthetic_response;
use super::{escape_html, esc, s};
use crate::cache::Cache;
use crate::domain::{Message, Session, Translation};

const ERROR: &str = "Could not translate this message.";
const CHANGED: &str = "The message changed before Teams translated it.";
const KNOWN_LANGUAGES: &str = "xx";
const SUCCESS: &str = "Success";
const BODY_LIMIT: u64 = 1_000_000;

pub fn target_language(tag: &str) -> Option<String> {
    let primary = tag.split(['-', '_']).next()?.trim();
    (primary.len() >= 2 && primary.len() <= 8 && primary.bytes().all(|b| b.is_ascii_alphabetic()))
        .then(|| primary.to_ascii_lowercase())
}

pub fn showing(message: &Message) -> Option<&Translation> {
    message.translation.as_ref().filter(|t| t.toggled && !t.body.trim().is_empty())
}

pub fn toggle(cache: &Cache, chat: &str, message_id: &str) -> Option<bool> {
    let mut messages = cache.load_messages(chat);
    let toggled = {
        let translation = messages.iter_mut().find(|m| m.id == message_id)?.translation.as_mut()?;
        if translation.body.trim().is_empty() {
            return None;
        }
        translation.toggled = !translation.toggled;
        translation.toggled
    };
    cache.save_messages(chat, &messages).ok()?;
    Some(toggled)
}

pub fn translate(
    session: &Session,
    cache: &Cache,
    chat: &str,
    message_id: &str,
    language: &str,
    dir: Option<&Path>,
) -> Result<(), String> {
    if chat.is_empty() || message_id.is_empty() {
        return Err(ERROR.into());
    }
    let target = target_language(language).ok_or(ERROR)?;
    let mut messages = cache.load_messages(chat);
    let (version, plain) = {
        let message = messages.iter().find(|m| m.id == message_id).ok_or(ERROR)?;
        (message.version.clone(), message.message_type.as_deref() == Some("Text"))
    };
    let url = format!(
        "{}/api/v1/chats/{}/messages/languages/{}",
        csa_base(session)?,
        esc(chat),
        esc(&target)
    );
    let correlation = super::realtime::uuid().ok_or(ERROR)?;
    let headers = BTreeMap::from([
        ("Accept", "application/json"),
        ("Content-Type", "application/json"),
        ("x-ms-request-id", correlation.as_str()),
        ("x-ms-use-acs-translation", "true"),
        ("x-ms-knownLanguages", KNOWN_LANGUAGES),
    ]);
    let request = json!([{"id": message_id}]);
    let answer = match dir {
        Some(dir) => {
            let line = json!({"type":"translate","method":"POST","url":url,"headers":headers,"body":request});
            let answer = synthetic_response(dir, "translate.json", line)?;
            if answer["status"].as_u64() != Some(200) {
                return Err(ERROR.into());
            }
            answer["body"].clone()
        }
        None => post(&url, &session.csa_token, &headers, &request)?,
    };
    let entry = answer
        .as_array()
        .and_then(|items| items.iter().find(|item| text(&item["id"]) == message_id))
        .ok_or(ERROR)?;
    let code = s(entry, "resultCode").unwrap_or_default();
    if code != SUCCESS {
        return Err(ERROR.into());
    }
    let response_version = text(&entry["version"]);
    if response_version != version {
        return Err(CHANGED.into());
    }
    let content = s(entry, "translatedContent").unwrap_or_default();
    let body = if plain {
        format!("<div>{}</div>", escape_html(&content))
    } else {
        content
    };
    if body.trim().is_empty() {
        return Err(ERROR.into());
    }
    let translation = Translation {
        body,
        subject: s(entry, "translatedSubject").unwrap_or_default(),
        title: s(entry, "translatedTitle").unwrap_or_default(),
        toggled: true,
        detected_language_code: s(&entry["detectedLanguage"], "languageId").unwrap_or_default(),
        target_language_code: target,
        version: response_version,
    };
    let target_message = messages.iter_mut().find(|m| m.id == message_id).ok_or(ERROR)?;
    target_message.translation = Some(translation);
    cache.save_messages(chat, &messages).map_err(|_| ERROR.to_string())
}

fn text(value: &Value) -> String {
    match value {
        Value::String(value) => value.clone(),
        Value::Number(value) => value.to_string(),
        _ => String::new(),
    }
}

fn csa_base(session: &Session) -> Result<String, String> {
    if !super::HttpTeamsRead::validate_csa_base(&session.csa_base) || session.csa_token.is_empty() {
        return Err(ERROR.into());
    }
    Ok(session.csa_base.trim_end_matches('/').to_string())
}

fn post(url: &str, token: &str, headers: &BTreeMap<&str, &str>, body: &Value) -> Result<Value, String> {
    let agent = ureq::Agent::new_with_config(
        ureq::Agent::config_builder()
            .http_status_as_error(false)
            .max_redirects(0)
            .timeout_global(Some(Duration::from_secs(15)))
            .build(),
    );
    let mut request = agent.post(url).header("Authorization", format!("Bearer {token}"));
    for (key, value) in headers {
        request = request.header(*key, *value);
    }
    let mut response = request.send_json(body).map_err(|_| ERROR.to_string())?;
    if response.status().as_u16() != 200 {
        return Err(ERROR.into());
    }
    response
        .body_mut()
        .with_config()
        .limit(BODY_LIMIT)
        .read_json::<Value>()
        .map_err(|_| ERROR.to_string())
}
