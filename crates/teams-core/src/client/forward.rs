use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};

use super::{esc, escape_html, message_envelope, new_chat::synthetic_response, parse::props_json, search_correlation};
use crate::domain::{Chat, Message, Session};

pub fn note_html(text: &str) -> Result<String, String> {
    if text.trim().is_empty() {
        return Ok(String::new());
    }
    let html: String = text.lines().map(|line| format!("<p>{}</p>", escape_html(line))).collect();
    if html.len() > 28_000 { return Err("Note too long.".into()); }
    Ok(html)
}

pub fn send(
    session: &Session, source: &str, message_id: &str, target: &str, client_id: &str, note: &str, synthetic: Option<&Path>,
) -> Result<(), String> {
    let url = format!("{}/v1/users/ME/conversations/{}/messages/forward", crate::lanes::messaging_base(session)?, esc(source));
    let properties = json!({"importance":"","links":"[]","mentions":"[]","onbehalfof":null,"files":"[]","formatVariant":"TEAMS"});
    let additional = message_envelope(session, target, client_id, note, "RichText/Html", &[], properties);
    let body = json!({
        "targetThreadIds":[target], "messageIds":[message_id],
        "additionalMessage":additional, "templateId":"basic_forward_message_template"
    });
    let correlation = search_correlation();
    let headers = [
        ("content-type","application/json"), ("x-ms-request-priority","0"),
        ("X-MS-Migration","True"), ("X-Ms-Test-User","False"), ("x-ms-client-request-id",correlation.as_str()),
    ];
    let response = if let Some(dir) = synthetic {
        let file = format!("forward-{}.json", crate::cache::digest_of(&[target]));
        let recorded = std::collections::BTreeMap::from(headers);
        synthetic_response(dir, &file, json!({"type":"forward_message","method":"POST","url":url,"headers":recorded,"body":body}))?
    } else {
        if session.messaging_token.is_empty() { return Err("Sign in again to forward a message.".into()); }
        let agent = ureq::Agent::new_with_config(ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(20))).build());
        let mut request = agent.post(&url).header("Authorization", format!("Bearer {}", session.messaging_token));
        for (name, value) in headers {
            request = request.header(name, value);
        }
        request.send_json(body).map_err(|_| "Teams could not confirm the forward.")?
            .body_mut().with_config().limit(1_000_000).read_json::<Value>().map_err(|_| "Invalid forward response.")?
    };
    let Some([item]) = response.as_array().map(Vec::as_slice) else { return Err("Invalid forward response.".into()) };
    if !matches!(item["statusCode"].as_u64(), Some(200..=299)) || !item["error"].is_null()
        || item["threadId"].as_str().is_some_and(|id| id != target) {
        return Err("Teams could not forward this message.".into());
    }
    Ok(())
}

pub fn attribution(message: &Message, chats: &[Chat], self_id: &str, self_name: &str) -> Option<String> {
    let raw = message.properties.as_deref().filter(|p| p.contains("originalMessageContext"))?;
    let properties = serde_json::from_str::<Value>(raw).ok()?;
    let context = props_json(&properties["originalMessageContext"])?;
    let mri = context["originalSender"].as_str()?;
    let source_id = context["originalThreadId"].as_str()?;
    let source = chats.iter().find(|c| c.id == source_id);
    let oid = mri.strip_prefix("8:orgid:").unwrap_or(mri);
    let author = if oid.eq_ignore_ascii_case(self_id) {
        self_name
    } else {
        source.into_iter().chain(chats).flat_map(|c| &c.members)
            .find(|m| (m.id.eq_ignore_ascii_case(mri) || m.id.eq_ignore_ascii_case(oid)) && !m.name.is_empty())
            .map_or(mri, |m| &m.name)
    };
    let title = source.map_or(source_id, |c| &c.title);
    Some(format!("Forwarded · {author} · {title}"))
}
