use teams_core::domain::{Chat, Folder, Message};

pub(crate) fn session_id_for(chat_id: &str) -> String {
    format!("ses_teams{}", &teams_core::cache::digest_of(&[chat_id])[..24])
}

pub(super) fn message_id_for(chat_id: &str, id: &str) -> String {
    format!("msg_teams{}", &teams_core::cache::digest_of(&[chat_id, id])[..24])
}

pub(crate) fn slug(name: &str) -> String {
    let out: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() { "chats".to_string() } else { trimmed }
}

pub(crate) fn project_key(chat: &Chat, folders: &[Folder]) -> (String, String) {
    if let Some(fid) = &chat.folder_id {
        if let Some(folder) = folders.iter().find(|f| &f.id == fid) {
            if !folder.name.is_empty() {
                return (format!("folder-{fid}"), folder.name.clone());
            }
        }
        return (format!("folder-{fid}"), "Chats".to_string());
    }
    if !chat.team_name.is_empty() {
        return (format!("team-{}", slug(&chat.team_name)), chat.team_name.clone());
    }
    ("chats".to_string(), "Chats".to_string())
}

pub(crate) fn message_text(message: &Message) -> String {
    teams_core::html::plain_text(&message.html).trim().to_string()
}

pub(crate) fn is_mine(message: &Message, self_id: &str, self_name: &str) -> bool {
    (!self_id.is_empty() && message.sender_id == self_id) || (!self_name.is_empty() && message.sender_name == self_name)
}
