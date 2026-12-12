use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use opencode_kernel::Slot;
use rune::TextStyle;
use rune::{Cx, El, NativeView, Tx, col, el, row, text};

use teams_core::cache::Cache;
use teams_core::client::{HttpTeamsRead, SkypeCred, TeamsRead};
use teams_core::domain::{Chat, Folder, Message, Session};

use crate::App;
use crate::palette::Pal;

const BODY: TextStyle = TextStyle::new(13.0, 440.0).lh(16.0);
const BODY_MED: TextStyle = TextStyle::new(13.0, 530.0).lh(16.0);
const CAPTION: TextStyle = TextStyle::new(12.0, 440.0).lh(16.0);

#[derive(Default)]
pub struct TeamsSlot {
    pub session: Option<Session>,
    pub cache: Option<Cache>,
    pub tx: Option<Sender<TeamsUpdate>>,
    pub rx: Option<Receiver<TeamsUpdate>>,
    pub last_fetch: Option<Instant>,
    pub fetching: bool,
    pub inspector_tab: String,
    pub chat_by_session: HashMap<String, String>,
    pub shared_lines: HashMap<String, Vec<String>>,
    pub native: NativeView,
    pub next_renew_at: Option<Instant>,
    pub renewing: bool,
    pub auth_failed: bool,
    pub silent_tried: bool,
    pub silent_running: bool,
    pub signin_sheet: bool,
    pub signin_started: Option<Instant>,
    pub signin_timed_out: bool,
    pub just_signed_in: bool,
    pub image_state: Option<Arc<Mutex<ImageFetchState>>>,
    pub image_fetch_installed: bool,
}

pub struct ImageFetchState {
    pub session: Option<Session>,
    pub cache: Option<Cache>,
    pub cred: Option<SkypeCred>,
}

static FIXTURE_PNG: &[u8] = include_bytes!("../assets/teams-inline.png");

fn image_magic_ok(bytes: &[u8]) -> bool {
    bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        || bytes.starts_with(b"\xff\xd8\xff")
        || bytes.starts_with(b"GIF87a")
        || bytes.starts_with(b"GIF89a")
        || (bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP")
        || bytes.starts_with(b"<svg")
        || bytes.starts_with(b"<?xml")
}

fn fetch_teams_image(state: &Arc<Mutex<ImageFetchState>>, url: &str) -> Result<Vec<u8>, String> {
    let access = teams_core::client::media_access(url)?;
    let (session, cache) = {
        let guard = state.lock().unwrap_or_else(|e| e.into_inner());
        (guard.session.clone(), guard.cache.clone())
    };
    if let Some(cache) = &cache {
        if let Some(bytes) = cache.load_image(url) {
            if image_magic_ok(&bytes) {
                return Ok(bytes);
            }
        }
    }
    #[cfg(debug_assertions)]
    if let Some(bytes) = mock_media(url) {
        let bytes = bytes?;
        if !image_magic_ok(&bytes) {
            return Err("media response is not an image".to_string());
        }
        if let Some(cache) = &cache {
            let _ = cache.save_image(url, &bytes);
        }
        return Ok(bytes);
    }
    // A signed-out headless run draws the bundled fixture's Teams image, so a scene never waits on
    // the network; a window reads the public URL as anyone can.
    if session.is_none() && crate::headless() {
        let host = url.strip_prefix("https://").unwrap_or(url).split('/').next().unwrap_or("");
        if host.ends_with(".teams.cdn.office.net") {
            return Ok(FIXTURE_PNG.to_vec());
        }
    }
    let cred = match access {
        teams_core::client::MediaAccess::Public => None,
        teams_core::client::MediaAccess::Skype => {
            let Some(session) = session else {
                return Err("signed out".to_string());
            };
            let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
            let now = teams_core::client::now_epoch_secs() as i64;
            let ready = guard.cred.as_ref().is_some_and(|c| c.expires > now + 60);
            if !ready {
                guard.cred = Some(teams_core::client::skype_credential(&session.directory_token)?);
            }
            Some(guard.cred.clone().ok_or_else(|| "no media credential".to_string())?)
        }
    };
    let bytes = teams_core::client::fetch_image(url, cred.as_ref())?;
    if !image_magic_ok(&bytes) {
        return Err("media response is not an image".to_string());
    }
    if let Some(cache) = &cache {
        let _ = cache.save_image(url, &bytes);
    }
    Ok(bytes)
}

/// A proof's stand-in for the Teams media transport: `<dir>/media.json` maps each URL to a file
/// in the same folder, and the bytes take the same checks and cache write a fetched image does.
#[cfg(debug_assertions)]
fn mock_media(url: &str) -> Option<Result<Vec<u8>, String>> {
    let dir = std::path::PathBuf::from(crate::arg("--teams-media-dir")?);
    let manifest = std::fs::read_to_string(dir.join("media.json")).ok()?;
    let map: HashMap<String, String> = serde_json::from_str(&manifest).ok()?;
    let cred = SkypeCred { token: "synthetic".into(), expires: i64::MAX, hosts: Vec::new() };
    Some(teams_core::client::fetch_image_with(url, Some(&cred), |target, auth| {
        let name = map.get(target).ok_or("missing synthetic media")?;
        if auth.is_some() != name.starts_with("protected-") {
            return Err("unexpected synthetic media authorization".into());
        }
        std::fs::read(dir.join(name)).map_err(|e| e.to_string())
    }))
}

pub fn install_image_fetch(s: &mut App) {
    let state = {
        let slot = s.kernel.slots.get_mut(&TEAMS);
        let state = slot.image_state.get_or_insert_with(|| {
            Arc::new(Mutex::new(ImageFetchState { session: None, cache: None, cred: None }))
        }).clone();
        slot.image_fetch_installed = true;
        state
    };
    sync_image_state(s);
    let web_state = state.clone();
    let web = Arc::new(move |url: &str| fetch_teams_image(&web_state, url));
    let files = Arc::new(move |_directory: &str, path: &str| -> Result<Vec<u8>, String> {
        if path.rsplit('/').next() == Some("40_f.png") {
            Ok(FIXTURE_PNG.to_vec())
        } else {
            Err("no local Teams image".to_string())
        }
    });
    s.composer_ext.attach.store.markdown.set_fetch(files, web);
}

pub fn ensure_image_fetch(s: &mut App) {
    let installed = s.kernel.slots.get(&TEAMS).image_fetch_installed;
    if !installed {
        install_image_fetch(s);
    }
}

fn sync_image_state(s: &mut App) {
    let (state, session, cache) = {
        let slot = s.kernel.slots.get(&TEAMS);
        (slot.image_state.clone(), slot.session.clone(), slot.cache.clone())
    };
    if let Some(state) = state {
        let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
        guard.session = session;
        guard.cache = cache;
        guard.cred = None;
    }
}

pub(crate) static TEAMS: Slot<TeamsSlot> = Slot::new();

pub const SIGNIN_OVERLAY_ID: &str = "dialog.teams_signin";

pub struct TeamsUpdate {
    pub json: String,
    pub shared: Option<(String, Vec<String>)>,
    pub session: Option<Session>,
    pub renew_failed: bool,
}

struct FetchOk {
    chats: Vec<Chat>,
    folders: Vec<Folder>,
    messages: Vec<(String, Vec<Message>)>,
    shared: Option<(String, Vec<String>)>,
    session: Option<Session>,
}

static ENABLED: OnceLock<bool> = OnceLock::new();

pub fn enabled() -> bool {
    *ENABLED.get_or_init(|| {
        if crate::flag("--no-teams") {
            return false;
        }
        if crate::flag("--teams") {
            return true;
        }
        if let Ok(v) = std::env::var("OPENTEAMS_TEAMS") {
            if v == "1" || v.eq_ignore_ascii_case("true") {
                return true;
            }
        }
        std::env::args().next().is_some_and(|a| a.contains("openteams-rune"))
    })
}

pub fn inspector_open() -> bool {
    enabled() && crate::flag("--teams-inspector")
}

fn session_id_for(chat_id: &str) -> String {
    format!("ses_teams{}", &teams_core::cache::digest_of(&[chat_id])[..24])
}

fn slug(name: &str) -> String {
    let out: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() { "chats".to_string() } else { trimmed }
}

fn project_key(chat: &Chat, folders: &[Folder]) -> (String, String) {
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

fn message_text(message: &Message) -> String {
    teams_core::html::plain_text(&message.html).trim().to_string()
}

fn is_mine(message: &Message, self_id: &str, self_name: &str) -> bool {
    (!self_id.is_empty() && message.sender_id == self_id) || (!self_name.is_empty() && message.sender_name == self_name)
}

fn reaction_glyph(key: &str) -> String {
    teams_core::emoji::PICKER
        .iter()
        .find(|(k, _)| *k == key)
        .map(|(_, glyph)| glyph.to_string())
        .unwrap_or_else(|| key.to_string())
}

fn swap_emoji_shortcodes(md: &str) -> String {
    let mut out = String::with_capacity(md.len());
    let mut rest = md;
    while let Some(at) = rest.find(':') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let token_len = after.bytes().take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'+' | b'-')).count();
        let token = &after[..token_len];
        if token_len >= 2 && after[token_len..].starts_with(':') {
            if let Some(glyph) = teams_core::emoji::PICKER.iter().find(|(k, _)| *k == token).map(|(_, g)| *g) {
                out.push_str(glyph);
            } else if token.starts_with('x') && token.len() == 17 && token[1..].bytes().all(|b| b.is_ascii_hexdigit()) {
            } else {
                out.push(':');
                out.push_str(token);
                out.push(':');
            }
            rest = &after[token_len + 1..];
        } else {
            out.push(':');
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

fn bold_mentions(md: &str, name: &str) -> String {
    let needle = format!("@{name}");
    let mut out = String::with_capacity(md.len());
    let mut in_code = false;
    for line in md.split_inclusive('\n') {
        if line.trim_start().starts_with("```") {
            in_code = !in_code;
            out.push_str(line);
            continue;
        }
        if in_code {
            out.push_str(line);
            continue;
        }
        let mut rest = line;
        loop {
            let Some(at) = rest.find(&needle) else {
                out.push_str(rest);
                break;
            };
            let already = at >= 2 && rest[..at].ends_with("**");
            out.push_str(&rest[..at]);
            if already {
                out.push_str(&needle);
            } else {
                out.push_str("**");
                out.push_str(&needle);
                out.push_str("**");
            }
            rest = &rest[at + needle.len()..];
        }
    }
    out
}

fn push_block(md: &mut String, text: &str, list: bool) {
    if text.trim().is_empty() {
        return;
    }
    if list {
        if !md.is_empty() && !md.ends_with('\n') {
            md.push('\n');
        }
    } else if !md.is_empty() {
        md.push_str("\n\n");
    }
    md.push_str(text);
}

fn body_markdown(message: &Message, by_id: &HashMap<String, &Message>) -> String {
    use teams_core::html::Block;
    let mut md = String::new();
    let mut has_quote = false;
    for block in teams_core::html::blocks(&message.html) {
        match block {
            Block::Para(t) => push_block(&mut md, &t, false),
            Block::Item(t) => {
                let numbered = t.split_once(". ").is_some_and(|(head, _)| !head.is_empty() && head.bytes().all(|b| b.is_ascii_digit()));
                let text = if numbered { t } else { format!("- {t}") };
                push_block(&mut md, &text, true);
            }
            Block::Quote(t) => {
                has_quote = true;
                let text: Vec<String> = t.lines().map(|line| format!("> {line}")).collect();
                push_block(&mut md, &text.join("\n"), false);
            }
            Block::Code(t) => push_block(&mut md, &format!("```\n{}\n```", t.trim_end_matches('\n')), false),
            Block::Image(url) => {
                let dest = if url.contains([' ', '(', ')']) { format!("<{url}>") } else { url.clone() };
                push_block(&mut md, &format!("![image]({dest})"), false);
            }
        }
    }
    let mut md = swap_emoji_shortcodes(&md);
    for mention in &message.mentions {
        if !mention.name.is_empty() {
            md = bold_mentions(&md, &mention.name);
        }
    }
    if !has_quote {
        if let Some(reply) = &message.reply_to {
            if let Some(original) = by_id.get(&reply.message_id) {
                let who = if original.sender_name.is_empty() { "Reply".to_string() } else { original.sender_name.clone() };
                let mut preview = teams_core::html::one_line(&message_text(original));
                if preview.chars().count() > 140 {
                    preview = format!("{}…", preview.chars().take(140).collect::<String>());
                }
                if !preview.is_empty() {
                    md = format!("> **{who}** {preview}\n\n{md}");
                }
            }
        }
    }
    for attachment in &message.attachments {
        if attachment.url.is_empty() {
            continue;
        }
        let label = if attachment.name.is_empty() { "Shared file" } else { &attachment.name };
        let size = if attachment.size.is_empty() { String::new() } else { format!(" ({})", attachment.size) };
        let dest = if attachment.url.contains([' ', '(', ')']) { format!("<{}>", attachment.url) } else { attachment.url.clone() };
        md = format!("{md}\n\n📎 [{label}]({dest}){size}");
    }
    if !message.reactions.is_empty() {
        let marks: Vec<String> = message.reactions.iter().map(|r| format!("{} {}", reaction_glyph(&r.key), r.count)).collect();
        md = format!("{md}\n\n{}", marks.join("  "));
    }
    md.trim().to_string()
}

fn fixture_json(
    chats: &[Chat],
    folders: &[Folder],
    messages: &HashMap<String, Vec<Message>>,
    self_name: &str,
    self_id: &str,
) -> (String, HashMap<String, String>) {
    let now = crate::wall_ms();
    let mut projects: Vec<serde_json::Value> = Vec::new();
    let mut project_ids: HashMap<String, String> = HashMap::new();
    let mut ensure_project = |key: &str, name: &str, projects: &mut Vec<serde_json::Value>| {
        if let Some(id) = project_ids.get(key) {
            return id.clone();
        }
        let id = format!("teams_{}", slug(key));
        project_ids.insert(key.to_string(), id.clone());
        projects.push(serde_json::json!({
            "id": id,
            "canonical": format!("/teams/{}", slug(name)),
            "vcs": "git",
            "time": {"created": now - 86_400_000, "updated": now, "active": now},
            "sandboxes": []
        }));
        id
    };
    for folder in folders {
        if !folder.id.is_empty() && !folder.name.is_empty() {
            ensure_project(&format!("folder-{}", folder.id), &folder.name, &mut projects);
        }
    }
    let mut sessions: Vec<serde_json::Value> = Vec::new();
    let mut out_messages: serde_json::Map<String, serde_json::Value> = serde_json::Map::new();
    let mut teams_ext: serde_json::Map<String, serde_json::Value> = serde_json::Map::new();
    let mut chat_by_session: HashMap<String, String> = HashMap::new();
    for (idx, chat) in chats.iter().enumerate() {
        let sid = session_id_for(&chat.id);
        chat_by_session.insert(sid.clone(), chat.id.clone());
        let (pkey, pname) = project_key(chat, folders);
        let pid = ensure_project(&pkey, &pname, &mut projects);
        let updated = teams_core::client::arrival_ms(&chat.ts)
            .map(|v| v as i64)
            .unwrap_or_else(|| now - (idx as i64) * 3_600_000);
        let created = updated.saturating_sub(86_400_000).max(0);
        sessions.push(serde_json::json!({
            "id": sid,
            "projectID": pid,
            "agent": "build",
            "model": {"id": "teams-chat", "providerID": "teams", "variant": ""},
            "cost": 0,
            "tokens": {"input": 0, "output": 0, "reasoning": 0, "cache": {"read": 0, "write": 0}},
            "time": {"created": created, "updated": updated, "idle": updated, "viewed": if chat.unread { created } else { updated }},
            "title": chat.title,
            "location": {"directory": format!("/teams/{}", slug(&pname))}
        }));
        let mut people: Vec<String> = Vec::new();
        for member in &chat.members {
            if !member.name.is_empty() && !people.contains(&member.name) {
                people.push(member.name.clone());
            }
        }
        let raw = messages.get(&chat.id);
        let mut items: Vec<serde_json::Value> = Vec::new();
        if let Some(list) = raw {
            let mut sorted: Vec<&Message> = list.iter().collect();
            sorted.sort_by_key(|m| teams_core::client::arrival_ms(&m.arrival).unwrap_or(0));
            let by_id: HashMap<String, &Message> = sorted.iter().map(|m| (m.id.clone(), *m)).collect();
            let mut idx = 0;
            while idx < sorted.len() {
                let first = sorted[idx];
                let first_mine = is_mine(first, self_id, self_name);
                let first_ms = teams_core::client::arrival_ms(&first.arrival).unwrap_or(0);
                let first_day = if first_ms > 0 { teams_core::client::local_day(first_ms) } else { i64::MIN };
                let mut end = idx + 1;
                while end < sorted.len() {
                    let next = sorted[end];
                    if is_mine(next, self_id, self_name) != first_mine {
                        break;
                    }
                    let same_sender = if !first.sender_id.is_empty() && !next.sender_id.is_empty() {
                        next.sender_id == first.sender_id
                    } else {
                        !first.sender_name.is_empty() && next.sender_name == first.sender_name
                    };
                    if !same_sender {
                        break;
                    }
                    let next_ms = teams_core::client::arrival_ms(&next.arrival).unwrap_or(0);
                    let next_day = if next_ms > 0 { teams_core::client::local_day(next_ms) } else { i64::MIN };
                    if next_day != first_day {
                        break;
                    }
                    end += 1;
                }
                let bodies: Vec<String> = sorted[idx..end].iter().map(|m| body_markdown(m, &by_id)).filter(|t| !t.trim().is_empty()).collect();
                idx = end;
                if bodies.is_empty() {
                    continue;
                }
                let at = teams_core::client::arrival_ms(&first.arrival).map(|v| v as i64).unwrap_or(updated);
                let mid = format!("msg_teams{}", &teams_core::cache::digest_of(&[&chat.id, &first.id])[..24]);
                let time_label = if first_ms > 0 { teams_core::client::local_time_label(first_ms) } else { String::new() };
                if first_mine {
                    let mut text = bodies.join("\n\n");
                    if !time_label.is_empty() {
                        text = format!("{text}\n\n*{time_label}*");
                    }
                    items.push(serde_json::json!({
                        "id": mid,
                        "type": "user",
                        "text": text,
                        "time": {"created": at}
                    }));
                } else {
                    let name = if first.sender_name.is_empty() { "Unknown".to_string() } else { first.sender_name.clone() };
                    if !people.contains(&name) {
                        people.push(name.clone());
                    }
                    let header = if time_label.is_empty() { format!("**{name}**") } else { format!("**{name}** · {time_label}") };
                    let text = format!("{header}\n\n{}", bodies.join("\n\n"));
                    items.push(serde_json::json!({
                        "id": mid,
                        "type": "assistant",
                        "agent": "build",
                        "model": {"id": "teams-chat", "providerID": "teams", "variant": ""},
                        "content": [{"type": "text", "text": text}],
                        "time": {"created": at, "completed": at + 5_000}
                    }));
                }
            }
        }
        if items.is_empty() && !chat.preview.is_empty() {
            let sender = chat
                .members
                .iter()
                .find(|m| m.id == chat.last_sender)
                .map(|m| m.name.clone())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| "Teams".to_string());
            if !people.contains(&sender) {
                people.push(sender.clone());
            }
            items.push(serde_json::json!({
                "id": format!("msg_teams{}", &teams_core::cache::digest_of(&[&chat.id, "preview"])[..24]),
                "type": "assistant",
                "agent": "build",
                "model": {"id": "teams-chat", "providerID": "teams", "variant": ""},
                "content": [{"type": "text", "text": format!("{sender}: {}", chat.preview)}],
                "time": {"created": updated, "completed": updated + 5_000}
            }));
        }
        out_messages.insert(sid.clone(), serde_json::Value::Array(items));
        teams_ext.insert(
            sid.clone(),
            serde_json::json!({"people": people, "shared": []}),
        );
    }
    let open = sessions.first().and_then(|s| s["id"].as_str().map(str::to_string));
    let tabs: Vec<serde_json::Value> = sessions
        .iter()
        .take(8)
        .filter_map(|s| s["id"].as_str().map(serde_json::Value::from))
        .collect();
    let root = serde_json::json!({
        "now": now,
        "home": std::env::var("HOME").unwrap_or_else(|_| "/Users/demo".to_string()),
        "agents": ["build"],
        "agent_list": [{"id": "build", "name": "build", "mode": "primary", "description": "The default agent."}],
        "files": [],
        "commands": [
            {"name": "new-chat", "description": "Start a new chat"},
            {"name": "search", "description": "Search chats and people"},
            {"name": "settings", "description": "Open settings"}
        ],
        "skills": [],
        "models": [{"id": "teams-chat", "provider": "teams", "group": "Teams", "name": "Teams Chat", "variants": [], "limit": {"context": 0}}],
        "projects": projects,
        "sessions": sessions,
        "messages": out_messages,
        "open": open,
        "tabs": tabs,
        "running": [],
        "requests": [],
        "status_events": [],
        "stream": {"events": []},
        "reply": [],
        "question": {},
        "vcs": {},
        "diffs": {},
        "file_contents": {},
        "teams": {"chats": teams_ext}
    });
    (root.to_string(), chat_by_session)
}

fn fixture_from_cache(cache: &Cache, session: Option<&Session>) -> Option<(String, HashMap<String, String>)> {
    let chats = cache.load_chats();
    if chats.is_empty() {
        return None;
    }
    let folders = cache.load_folders();
    let mut messages: HashMap<String, Vec<Message>> = HashMap::new();
    for chat in &chats {
        let list = cache.load_messages(&chat.id);
        if !list.is_empty() {
            messages.insert(chat.id.clone(), list);
        }
    }
    let (name, id) = session
        .map(|s| (s.display_name.clone(), s.account_id.clone()))
        .unwrap_or_default();
    Some(fixture_json(&chats, &folders, &messages, &name, &id))
}

fn fetch_data(session: &Session, cache: &Cache, selected: Option<String>) -> Result<FetchOk, String> {
    let client = HttpTeamsRead::new(session.clone());
    let (mut chats, _) = client.chats(None)?;
    let folders = client.folders()?;
    for chat in chats.iter_mut() {
        chat.folder_id = folders
            .iter()
            .find(|f| f.chat_ids.contains(&chat.id))
            .map(|f| f.id.clone());
    }
    let mut messages: Vec<(String, Vec<Message>)> = Vec::new();
    let mut shared: Option<(String, Vec<String>)> = None;
    if let Some(chat_id) = &selected {
        let (msgs, _) = client.messages(chat_id, None)?;
        let is_unread = chats.iter().any(|c| &c.id == chat_id && c.unread);
        if is_unread {
            if let Some(latest) = msgs.iter().max_by_key(|m| teams_core::client::arrival_ms(&m.arrival).unwrap_or(0)) {
                if client.mark_read(chat_id, latest).is_ok() {
                    for c in chats.iter_mut() {
                        if &c.id == chat_id {
                            c.unread = false;
                            c.unread_count = 0;
                        }
                    }
                }
            }
        }
        let _ = cache.save_messages(chat_id, &msgs);
        if let Ok(items) = teams_core::client::shared_items(session, chat_id) {
            let lines: Vec<String> = items
                .iter()
                .filter_map(|item| {
                    let title = if item.title.is_empty() { item.url.clone() } else { item.title.clone() };
                    if title.is_empty() {
                        None
                    } else if item.shared_by.is_empty() {
                        Some(format!("{} - {}", item.kind, title))
                    } else {
                        Some(format!("{} - {} ({})", item.kind, title, item.shared_by))
                    }
                })
                .collect();
            shared = Some((session_id_for(chat_id), lines));
        }
        messages.push((chat_id.clone(), msgs));
    }
    let _ = cache.save_chats(&chats);
    let _ = cache.save_folders(&folders);
    Ok(FetchOk { chats, folders, messages, shared, session: None })
}

fn run_fetch(session: Session, cache: Cache, selected: Option<String>) -> Result<FetchOk, String> {
    match fetch_data(&session, &cache, selected.clone()) {
        Ok(ok) => Ok(ok),
        Err(e) if e.contains("HTTP 401") || e.contains("HTTP 403") => match teams_core::client::renew_session(&session) {
            Ok(renewed) => {
                let _ = teams_core::keychain::save_session(&renewed);
                let kept = selected.clone();
                match fetch_data(&renewed, &cache, kept) {
                    Ok(mut ok) => {
                        ok.session = Some(renewed);
                        Ok(ok)
                    }
                    Err(e2) => Err(format!("{e}; retry: {e2}")),
                }
            }
            Err(re) => Err(format!("{e}; renewal: {re}")),
        },
        Err(e) => Err(e),
    }
}

fn spawn_renew(session: Session, tx: Sender<TeamsUpdate>) {
    std::thread::spawn(move || {
        let update = match teams_core::client::renew_session(&session) {
            Ok(renewed) => {
                let _ = teams_core::keychain::save_session(&renewed);
                TeamsUpdate { json: String::new(), shared: None, session: Some(renewed), renew_failed: false }
            }
            Err(_) => TeamsUpdate { json: String::new(), shared: None, session: None, renew_failed: true },
        };
        let _ = tx.send(update);
    });
}

fn auth_live_context(slot: &TeamsSlot) -> bool {
    enabled() && !crate::headless() && !crate::demo::requested() && slot.cache.is_some() && slot.tx.is_some()
}

pub fn startup_fixture(app: &mut App) -> Option<String> {
    if !enabled() || crate::demo::requested() {
        return None;
    }
    let session = if crate::headless() {
        None
    } else {
        teams_core::keychain::load_session().filter(|s| s.is_signed_in())
    };
    let (json, mapping, live_session, cache, auth_failed) = match session {
        Some(sess) => {
            let cache = Cache::for_session(&sess.account_id, &sess.tenant_id);
            match fixture_from_cache(&cache, Some(&sess)) {
                Some((json, mapping)) => (Some(json), mapping, Some(sess), cache, false),
                None => match run_fetch(sess.clone(), cache.clone(), None) {
                    Ok(ok) => {
                        let messages: HashMap<String, Vec<Message>> = ok.messages.into_iter().collect();
                        let (json, mapping) = fixture_json(&ok.chats, &ok.folders, &messages, &sess.display_name, &sess.account_id);
                        (Some(json), mapping, Some(sess), cache, false)
                    }
                    Err(_) => (None, HashMap::new(), Some(sess), cache, true),
                },
            }
        }
        None => {
            let cache = Cache::unpartitioned();
            match fixture_from_cache(&cache, None) {
                Some((json, mapping)) => (Some(json), mapping, None, cache, false),
                None => (None, HashMap::new(), None, cache, false),
            }
        }
    };
    let (tx, rx) = channel();
    let last_fetch = if live_session.is_some() {
        Instant::now().checked_sub(Duration::from_secs(31))
    } else {
        Some(Instant::now())
    };
    let renew_at_startup = live_session
        .as_ref()
        .is_some_and(|sess| !auth_failed && teams_core::client::proactive_renew_due(sess, teams_core::client::now_epoch_secs()));
    {
        let slot = app.kernel.slots.get_mut(&TEAMS);
        slot.session = live_session.clone();
        slot.cache = Some(cache);
        slot.tx = Some(tx.clone());
        slot.rx = Some(rx);
        slot.chat_by_session = mapping;
        slot.last_fetch = last_fetch;
        slot.fetching = false;
        slot.auth_failed = auth_failed;
        slot.next_renew_at = if live_session.is_some() && !auth_failed {
            Some(Instant::now() + Duration::from_secs(45 * 60))
        } else {
            None
        };
        slot.renewing = renew_at_startup;
    }
    if renew_at_startup {
        if let Some(sess) = live_session {
            spawn_renew(sess, tx);
        }
    }
    json
}

fn adopt_session(s: &mut App, sess: Session, via_sheet: bool) -> bool {
    let _ = teams_core::keychain::save_session(&sess);
    teams_core::signin::silent_stop();
    let cache = Cache::for_session(&sess.account_id, &sess.tenant_id);
    let cached = fixture_from_cache(&cache, Some(&sess));
    {
        let slot = s.kernel.slots.get_mut(&TEAMS);
        slot.session = Some(sess.clone());
        slot.cache = Some(cache);
        slot.auth_failed = false;
        slot.silent_running = false;
        slot.next_renew_at = Some(Instant::now() + Duration::from_secs(45 * 60));
        slot.last_fetch = Instant::now().checked_sub(Duration::from_secs(31));
        if via_sheet {
            slot.just_signed_in = true;
            slot.signin_timed_out = false;
        } else {
            slot.signin_sheet = false;
            slot.just_signed_in = false;
        }
        if let Some((_, mapping)) = &cached {
            slot.chat_by_session = mapping.clone();
        }
    }
    if let Some((json, _)) = cached {
        s.load_fixture(&json);
    }
    sync_image_state(s);
    true
}

fn drive_auth(s: &mut App) -> bool {
    let mut changed = false;
    let (session, tx, live) = {
        let slot = s.kernel.slots.get_mut(&TEAMS);
        (slot.session.clone(), slot.tx.clone(), auth_live_context(slot))
    };
    if !live {
        return false;
    }
    let Some(tx) = tx else { return false };
    let expiring = session.as_ref().is_some_and(|sess| teams_core::client::proactive_renew_due(sess, teams_core::client::now_epoch_secs()));
    let (spawn, silent_kick) = {
        let slot = s.kernel.slots.get_mut(&TEAMS);
        let periodic = slot.next_renew_at.is_some_and(|t| Instant::now() >= t);
        let spawn = session.is_some() && !slot.renewing && !slot.auth_failed && (expiring || periodic);
        if spawn {
            slot.renewing = true;
            slot.next_renew_at = Some(Instant::now() + Duration::from_secs(45 * 60));
        }
        let silent_kick = !slot.silent_tried && !slot.silent_running && (slot.session.is_none() || slot.auth_failed);
        if silent_kick {
            slot.silent_tried = true;
            slot.silent_running = true;
        }
        (spawn, silent_kick)
    };
    if spawn {
        if let Some(sess) = &session {
            spawn_renew(sess.clone(), tx);
        }
    }
    if silent_kick {
        teams_core::signin::silent_start();
    }
    let silent_running = s.kernel.slots.get_mut(&TEAMS).silent_running;
    if silent_running {
        match teams_core::signin::silent_poll() {
            teams_core::signin::SilentOutcome::Ready(sess) => changed |= adopt_session(s, sess, false),
            teams_core::signin::SilentOutcome::Failed => {
                teams_core::signin::silent_stop();
                let slot = s.kernel.slots.get_mut(&TEAMS);
                slot.silent_running = false;
                slot.signin_sheet = true;
                slot.signin_started = Some(Instant::now());
                slot.signin_timed_out = false;
                slot.just_signed_in = false;
                changed = true;
            }
            teams_core::signin::SilentOutcome::Pending => {}
        }
    }
    let (sheet_open, just_signed, native, started) = {
        let slot = s.kernel.slots.get_mut(&TEAMS);
        (slot.signin_sheet, slot.just_signed_in, slot.native.clone(), slot.signin_started)
    };
    if sheet_open && !just_signed {
        teams_core::signin::ensure_attached(&native);
        if let Some(sess) = teams_core::signin::poll_scrape(&native) {
            changed |= adopt_session(s, sess, true);
        } else if started.is_some_and(|t| t.elapsed() >= Duration::from_secs(300)) {
            let slot = s.kernel.slots.get_mut(&TEAMS);
            if !slot.signin_timed_out {
                slot.signin_timed_out = true;
                changed = true;
            }
        }
    }
    changed
}

pub fn poll(s: &mut App, _now: f64, _tx: &mut Tx) -> bool {
    if !enabled() || crate::headless() {
        return false;
    }
    let update = {
        let slot = s.kernel.slots.get_mut(&TEAMS);
        let update = slot.rx.as_ref().and_then(|rx| rx.try_recv().ok());
        if update.is_some() {
            slot.fetching = false;
            slot.renewing = false;
        }
        update
    };
    if let Some(update) = update {
        let applied = update.session.is_some() || update.renew_failed;
        {
            let slot = s.kernel.slots.get_mut(&TEAMS);
            if update.renew_failed {
                slot.auth_failed = true;
            }
            if let Some(sess) = &update.session {
                slot.session = Some(sess.clone());
                slot.auth_failed = false;
                slot.next_renew_at = Some(Instant::now() + Duration::from_secs(45 * 60));
            }
            if let Some((sid, lines)) = &update.shared {
                slot.shared_lines.insert(sid.clone(), lines.clone());
            }
        }
        if !update.json.is_empty() {
            s.load_fixture(&update.json);
            return true;
        }
        if applied && update.session.is_some() {
            sync_image_state(s);
            return true;
        }
    }
    let changed = drive_auth(s);
    let (session, cache, selected, tx, due) = {
        let slot = s.kernel.slots.get_mut(&TEAMS);
        let route_chat = match &*s.route {
            crate::Route::Session { id, .. } => slot.chat_by_session.get(id.as_str()).cloned(),
            _ => None,
        };
        let due = slot.session.is_some()
            && !slot.fetching
            && slot.tx.is_some()
            && slot
                .last_fetch
                .is_some_and(|t| t.elapsed() >= Duration::from_secs(30));
        if due {
            slot.fetching = true;
            slot.last_fetch = Some(Instant::now());
        }
        (
            slot.session.clone(),
            slot.cache.clone(),
            route_chat,
            slot.tx.clone(),
            due,
        )
    };
    if due {
        if let (Some(session), Some(cache), Some(tx)) = (session, cache, tx) {
            std::thread::spawn(move || {
                let update = match run_fetch(session.clone(), cache, selected) {
                    Ok(ok) => {
                        let messages: HashMap<String, Vec<Message>> = ok.messages.into_iter().collect();
                        let (json, _) = fixture_json(
                            &ok.chats,
                            &ok.folders,
                            &messages,
                            &session.display_name,
                            &session.account_id,
                        );
                        TeamsUpdate { json, shared: ok.shared, session: ok.session, renew_failed: false }
                    }
                    Err(e) => TeamsUpdate {
                        json: String::new(),
                        shared: None,
                        session: None,
                        renew_failed: e.contains("401") || e.contains("403") || e.contains("renewal"),
                    },
                };
                let _ = tx.send(update);
            });
        }
    }
    changed
}

pub fn send_fixture(s: &App, session_id: &str, text: &str) -> bool {
    let (session, cache, tx, chat_id) = {
        let slot = s.kernel.slots.untracked(&TEAMS);
        (
            slot.session.clone(),
            slot.cache.clone(),
            slot.tx.clone(),
            slot.chat_by_session.get(session_id).cloned(),
        )
    };
    let (Some(session), Some(cache), Some(tx), Some(chat_id)) = (session, cache, tx, chat_id) else {
        return false;
    };
    let text = text.to_string();
    std::thread::spawn(move || {
        if teams_core::client::send_message(&session, &chat_id, &text, None).is_err() {
            let _ = tx.send(TeamsUpdate { json: String::new(), shared: None, session: None, renew_failed: false });
            return;
        }
        let client = HttpTeamsRead::new(session.clone());
        if let Ok((msgs, _)) = client.messages(&chat_id, None) {
            let _ = cache.save_messages(&chat_id, &msgs);
        }
        let _ = tx.send(match fixture_from_cache(&cache, Some(&session)) {
            Some((json, _)) => TeamsUpdate { json, shared: None, session: None, renew_failed: false },
            None => TeamsUpdate { json: String::new(), shared: None, session: None, renew_failed: false },
        });
    });
    true
}

fn person_row(p: &Pal, name: &str) -> El {
    let initial: String = name.chars().next().unwrap_or('?').to_uppercase().collect();
    row()
        .key(format!("teams-person-{name}"))
        .w_full()
        .h(36.0)
        .px(10.0)
        .gap(10.0)
        .center_y()
        .child(
            el()
                .size(28.0, 28.0)
                .radius(6.0)
                .fill(p.layer2)
                .center()
                .child(text(initial).font(BODY_MED).color(p.text)),
        )
        .child(text(name.to_string()).font(BODY).color(p.text).grow(1.0).shrink().truncate())
}

fn line_row(p: &Pal, key: &str, label: &str) -> El {
    row()
        .key(key.to_string())
        .w_full()
        .min_h(32.0)
        .px(10.0)
        .py(6.0)
        .center_y()
        .child(text(label.to_string()).font(BODY).color(p.text).grow(1.0).shrink().truncate())
}

pub fn inspector(s: &App, p: &Pal, session_id: &str) -> El {
    let arg_tab = crate::arg("--teams-inspector-tab").unwrap_or_default();
    let slot_tab = s.kernel.slots.get(&TEAMS).inspector_tab.clone();
    let tab = if !arg_tab.is_empty() {
        arg_tab
    } else if slot_tab.is_empty() {
        "people".to_string()
    } else {
        slot_tab
    };
    let tab_button = |key: &'static str, label: &'static str, value: &'static str| {
        let active = tab == value;
        row()
            .key(format!("teams-inspector-tab-{key}"))
            .role("button")
            .grow(1.0)
            .h(34.0)
            .center()
            .on_press(move |s: &mut App, _tx: &mut Tx| {
                s.kernel.slots.get_mut(&TEAMS).inspector_tab = value.to_string();
            })
            .child(
                text(label)
                    .font(BODY_MED)
                    .color(if active { p.text } else { p.muted }),
            )
    };
    let ext = s.fixture_run.fixture["teams"]["chats"][session_id].clone();
    let mut content: Vec<El> = Vec::new();
    if tab == "search" {
        content.push(
            text("Chats")
                .font(CAPTION)
                .color(p.faint)
                .px(10.0)
                .pt(10.0)
                .pb(2.0),
        );
        for (idx, info) in s.sessions.iter().take(14).enumerate() {
            content.push(line_row(p, &format!("teams-search-{idx}"), &info.title));
        }
        if content.len() == 1 {
            content.push(line_row(p, "teams-search-empty", "No chats yet"));
        }
    } else if tab == "shared" {
        let from_slot = s
            .kernel
            .slots
            .untracked(&TEAMS)
            .shared_lines
            .get(session_id)
            .cloned();
        let lines: Vec<String> = match from_slot {
            Some(lines) => lines,
            None => ext["shared"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|item| {
                    let title = item["title"].as_str().unwrap_or("");
                    if title.is_empty() {
                        return None;
                    }
                    let by = item["by"].as_str().unwrap_or("");
                    let kind = item["kind"].as_str().unwrap_or("file");
                    if by.is_empty() {
                        Some(format!("{kind} - {title}"))
                    } else {
                        Some(format!("{kind} - {title} ({by})"))
                    }
                })
                .collect(),
        };
        content.push(
            text("Shared in this chat")
                .font(CAPTION)
                .color(p.faint)
                .px(10.0)
                .pt(10.0)
                .pb(2.0),
        );
        if lines.is_empty() {
            content.push(line_row(p, "teams-shared-empty", "No shared items yet"));
        }
        for (idx, line) in lines.iter().enumerate() {
            content.push(line_row(p, &format!("teams-shared-{idx}"), line));
        }
    } else {
        content.push(
            text("People in this chat")
                .font(CAPTION)
                .color(p.faint)
                .px(10.0)
                .pt(10.0)
                .pb(2.0),
        );
        let people: Vec<String> = ext["people"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect();
        if people.is_empty() {
            content.push(person_row(p, "No members listed"));
        }
        for name in &people {
            content.push(person_row(p, name));
        }
    }
    col()
        .key("teams-inspector")
        .w(340.0)
        .h_full()
        .fill(p.bg_base)
        .child(
            row()
                .key("teams-inspector-tabs")
                .w_full()
                .h(38.0)
                .px(6.0)
                .gap(2.0)
                .center_y()
                .child(tab_button("people", "People", "people"))
                .child(tab_button("search", "Search", "search"))
                .child(tab_button("shared", "Shared", "shared")),
        )
        .child(el().key("teams-inspector-rule").w_full().h(1.0).fill(p.border))
        .child(col().key("teams-inspector-body").w_full().grow(1.0).shrink().min_h(0.0).children(content))
}

pub fn account_label(s: &App) -> Option<String> {
    let slot = s.kernel.slots.untracked(&TEAMS);
    slot.session.as_ref().map(|sess| {
        if sess.display_name.is_empty() {
            sess.account_id.clone()
        } else {
            sess.display_name.clone()
        }
    })
}

pub fn auth_ui_active(s: &App) -> bool {
    if !enabled() || crate::headless() || crate::demo::requested() {
        return false;
    }
    let slot = s.kernel.slots.untracked(&TEAMS);
    slot.cache.is_some() && slot.session.is_none()
}

pub fn open_signin(s: &mut App, _tx: &mut Tx) {
    let native = {
        let slot = s.kernel.slots.get_mut(&TEAMS);
        slot.signin_sheet = true;
        slot.signin_started = Some(Instant::now());
        slot.signin_timed_out = false;
        slot.just_signed_in = false;
        slot.native.clone()
    };
    teams_core::signin::reload(&native);
}

pub fn close_signin(s: &mut App) {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    slot.signin_sheet = false;
    slot.just_signed_in = false;
    slot.signin_timed_out = false;
}

pub fn sign_out(s: &mut App) {
    teams_core::signin::silent_stop();
    let _ = teams_core::keychain::delete_session();
    let slot = s.kernel.slots.get_mut(&TEAMS);
    slot.session = None;
    slot.next_renew_at = None;
    slot.renewing = false;
    slot.auth_failed = false;
    slot.silent_tried = true;
    slot.silent_running = false;
    slot.signin_sheet = false;
    slot.just_signed_in = false;
    slot.signin_timed_out = false;
    drop(slot);
    sync_image_state(s);
}

pub fn force_signin_sheet(s: &mut App) {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    slot.signin_sheet = true;
    slot.signin_started = Some(Instant::now());
    slot.signin_timed_out = false;
    slot.just_signed_in = false;
}

fn sheet_button(p: &Pal, key: &str, label: &str, primary: bool, on_press: impl Fn(&mut App, &mut Tx) + 'static) -> El {
    row()
        .key(key.to_string())
        .role("button")
        .label(label.to_string())
        .h(32.0)
        .px(14.0)
        .center()
        .radius(6.0)
        .fill(if primary { p.text } else { p.layer2 })
        .hover(p.hover)
        .on_press(on_press)
        .child(text(label.to_string()).font(BODY_MED).color(if primary { p.bg_base } else { p.text }))
}

pub fn signin_dialog(s: &App, p: &Pal, _cx: &Cx<App>) -> Vec<El> {
    if !enabled() || crate::demo::requested() {
        return Vec::new();
    }
    let (open, just_signed, timed_out, name, native) = {
        let slot = s.kernel.slots.get(&TEAMS);
        (
            slot.signin_sheet,
            slot.just_signed_in,
            slot.signin_timed_out,
            slot.session.as_ref().map(|sess| sess.display_name.clone()),
            slot.native.clone(),
        )
    };
    if !open {
        return Vec::new();
    }
    let (title, subtitle) = if just_signed {
        ("Signed in".to_string(), format!("Signed in as {}. Your session is saved in this app's item in your Mac Keychain.", name.unwrap_or_default()))
    } else if timed_out {
        ("Sign in to Microsoft Teams".to_string(), "The sign-in page did not finish in time. Retry loads it again.".to_string())
    } else {
        (
            "Sign in to Microsoft Teams".to_string(),
            "Finish signing in in the page below, including any MFA prompt. This sheet continues on its own when Microsoft hands back your session. Tick \"Stay signed in\" if Microsoft offers it.".to_string(),
        )
    };
    let mut buttons: Vec<El> = Vec::new();
    if just_signed {
        buttons.push(sheet_button(p, "teams-signin-continue", "Continue", true, |s: &mut App, _tx: &mut Tx| {
            close_signin(s);
        }));
    } else {
        if timed_out {
            buttons.push(sheet_button(p, "teams-signin-retry", "Retry", true, |s: &mut App, tx: &mut Tx| {
                open_signin(s, tx);
            }));
        }
        buttons.push(sheet_button(p, "teams-signin-cancel", "Cancel", false, |s: &mut App, _tx: &mut Tx| {
            close_signin(s);
        }));
    }
    let mut body = col()
        .key("teams-signin-card")
        .w(760.0)
        .padding(20.0)
        .gap(12.0)
        .child(text(title).font(TextStyle::new(16.0, 530.0).lh(20.0)).color(p.text))
        .child(text(subtitle).font(BODY).color(p.muted).wrap());
    if !just_signed {
        body = body.child(
            el()
                .key("teams-signin-slot")
                .w_full()
                .h(420.0)
                .radius(6.0)
                .fill(p.layer2)
                .native_view(&native),
        );
    }
    body = body.child(row().key("teams-signin-buttons").w_full().gap(8.0).justify_end().children(buttons));
    let card = opencode_ui::widgets::dialog_card(p, opencode_ui::widgets::DialogKind::Form).child(body);
    opencode_ui::widgets::modal("teams-signin", p, card, None)
}
