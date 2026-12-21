use serde_json::json;

use super::{esc, messaging_perform, write_synthetic_outbound};
use crate::domain::Session;

pub fn delete_message(session: &Session, chat_id: &str, message_id: &str) -> Result<(), String> {
    if let Some(path) = std::env::var_os("OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND") {
        let line = json!({"type":"delete", "chat":chat_id, "messageId":message_id});
        write_synthetic_outbound(&path, &line);
        return Ok(());
    }
    messaging_perform(
        session,
        chat_id,
        &format!("/messages/{}", esc(message_id)),
        "DELETE",
        Some("behavior=softDelete"),
        None,
    )?;
    Ok(())
}

pub fn undo_delete(session: &Session, chat_id: &str, message_id: &str) -> Result<(), String> {
    let suffix = format!("/messages/{}/properties", esc(message_id));
    let body = json!({"deletetime":null});
    if let Some(path) = std::env::var_os("OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND") {
        let url = format!("{}/v1/users/ME/conversations/{}{}?name=deletetime",
            session.messaging_base.trim_end_matches('/'), esc(chat_id), suffix);
        let line = json!({"type":"undelete", "chat":chat_id, "messageId":message_id,
            "method":"DELETE", "url":url, "body":body});
        write_synthetic_outbound(&path, &line);
        return Ok(());
    }
    messaging_perform(session, chat_id, &suffix, "DELETE", Some("name=deletetime"), Some(body))?;
    Ok(())
}
