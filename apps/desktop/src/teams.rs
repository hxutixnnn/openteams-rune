use session_view::palette::Elevate;
use opencode_ui::popup::{Align, Item, Menu, MenuButton as _};
use rune_theme_opencode::icons as ic;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use opencode_kernel::Slot;
use opencode_i18n::date::{self, Style};
use rune::TextStyle;
use rune::{Cx, El, NativeView, Tx, col, el, row, text};

use teams_core::cache::Cache;
use teams_core::client::{HttpTeamsRead, SkypeCred, TeamsRead};
use teams_core::domain::{Chat, Folder, Message, Person, Session};

use crate::App;
use crate::palette::Pal;

const BODY: TextStyle = TextStyle::new(13.0, 440.0).lh(16.0);
const BODY_MED: TextStyle = TextStyle::new(13.0, 530.0).lh(16.0);
const CAPTION: TextStyle = TextStyle::new(12.0, 440.0).lh(16.0);

fn synthetic_teams_dir() -> Option<std::path::PathBuf> {
    (crate::headless() && std::env::var_os("OPENTEAMS_RUNE_CACHE_DIR").is_some())
        .then(|| std::env::var_os("OPENTEAMS_RUNE_SYNTHETIC_TEAMS"))
        .flatten()
        .map(std::path::PathBuf::from)
}

fn synthetic_session() -> Session {
    Session {
        account_id: "synthetic-account".to_string(),
        tenant_id: "synthetic-tenant".to_string(),
        display_name: "Synthetic User".to_string(),
        csa_base: "https://teams.cloud.microsoft/api/csa/synthetic".to_string(),
        csa_token: "synthetic".to_string(),
        messaging_base: "https://teams.cloud.microsoft/api/chatsvc".to_string(),
        messaging_token: "synthetic".to_string(),
        refresh_token: "synthetic".to_string(),
        client_id: "synthetic".to_string(),
        ..Session::default()
    }
}

fn synthetic_array<T: serde::de::DeserializeOwned>(path: &std::path::Path) -> Vec<T> {
    std::fs::read(path)
        .ok()
        .and_then(|body| serde_json::from_slice(&body).ok())
        .unwrap_or_default()
}

fn synthetic_delay() {
    let delay = std::env::var("OPENTEAMS_RUNE_SYNTHETIC_LATENCY_MS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(75);
    if delay > 0 {
        std::thread::sleep(Duration::from_millis(delay));
    }
}

fn synthetic_sidebar(dir: &std::path::Path, cache: &Cache) -> (Vec<Chat>, Vec<Folder>) {
    rune::marks::mark("teams.fetch.start");
    synthetic_delay();
    let mut chats: Vec<Chat> = synthetic_array(&dir.join("chats.json"));
    let folders: Vec<Folder> = synthetic_array(&dir.join("folders.json"));
    for chat in chats.iter_mut() {
        chat.folder_id = folders
            .iter()
            .find(|f| f.chat_ids.contains(&chat.id))
            .map(|f| f.id.clone());
    }
    rune::marks::mark("teams.fetch.chats");
    let _ = cache.save_chats(&chats);
    let _ = cache.save_folders(&folders);
    (chats, folders)
}

fn synthetic_messages(dir: &std::path::Path, cache: &Cache, chat_id: &str) -> Vec<Message> {
    synthetic_delay();
    let list: Vec<Message> = synthetic_array(&dir.join(format!("messages/{chat_id}.json")));
    if !list.is_empty() {
        let _ = cache.save_messages(chat_id, &list);
        rune::marks::mark("teams.fetch.history");
    }
    list
}

#[derive(Default)]
pub struct TeamsSlot {
    pub session: Option<Session>,
    pub cache: Option<Cache>,
    pub tx: Option<Sender<TeamsUpdate>>,
    pub rx: Option<Receiver<TeamsUpdate>>,
    pub inspector_tab: String,
    pub chat_by_session: HashMap<String, String>,
    selected_chat: Option<String>,
    generation: u64,
    history: Option<Receiver<String>>,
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
    pub avatars_pumping: bool,
    pub recent_emoji: Vec<teams_core::recent_emoji::Entry>,
    pub lanes: teams_core::lanes::Lanes,
    pub emoji_page: (String, usize),
    pub reply_to: Option<(String, teams_core::client::ReplyQuote)>,
    pub local_reactions: HashMap<(String, String), bool>,
    pub reaction_version: u64,
    pub editing: Option<(String, String, String, String)>,
    pub edited_text: HashMap<String, String>,
    pub deleted_ids: std::collections::HashSet<String>,
    pub mention_index: usize,
    pub mention_dismissed: Option<usize>,
    pub search_query: rune::TextEdit,
    pub highlighted_message: Option<String>,
    pub unread_overrides: HashMap<String, usize>,
    pub unread_only: bool,
    pub unread_version: u64,
    pub inspector_visible: Option<bool>,
    pub pinned_overrides: HashMap<String, bool>,
    pub chat_pinned_overrides: HashMap<String, bool>,
    pub chat_muted_overrides: HashMap<String, bool>,
    pub drafts: HashMap<String, String>,
    pub active_draft_session: Option<String>,
    pub typing_cleared: std::collections::HashSet<String>,
    pub compact_density: bool,
    pub copied_message: Option<String>,
    pub sidebar_filter: rune::TextEdit,
}

pub struct ImageFetchState {
    pub session: Option<Session>,
    pub cache: Option<Cache>,
    pub cred: Option<SkypeCred>,
    pub scope: String,
    pub index: teams_core::avatars::AvatarIndex,
    pub claims: teams_core::avatars::Claims,
    pub queue: Vec<String>,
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
            Arc::new(Mutex::new(ImageFetchState {
                session: None,
                cache: None,
                cred: None,
                scope: String::new(),
                index: teams_core::avatars::AvatarIndex::default(),
                claims: teams_core::avatars::Claims::new(),
                queue: Vec::new(),
            }))
        }).clone();
        slot.image_fetch_installed = true;
        state
    };
    sync_image_state(s);
    let web_state = state.clone();
    let web = Arc::new(move |url: &str| fetch_teams_image(&web_state, url));
    let files = Arc::new(move |directory: &str, path: &str| -> Result<Vec<u8>, String> {
        if path == "avatar.jpg"
            && let Some((scope, key)) = directory.strip_prefix(PHOTO_DIR).and_then(|dir| dir.split_once(':'))
        {
            return fetch_photo(&state, scope, key);
        }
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
        let scope = photo_scope(session.as_ref());
        let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
        if guard.scope != scope {
            guard.scope = scope;
            guard.index = cache.as_ref().map(teams_core::avatars::load_index).unwrap_or_default();
            guard.queue.clear();
        }
        guard.session = session;
        guard.cache = cache;
        guard.cred = None;
    }
}

pub(crate) static TEAMS: Slot<TeamsSlot> = Slot::new();

pub const SIGNIN_OVERLAY_ID: &str = "dialog.teams_signin";

#[derive(Default)]
pub struct TeamsUpdate {
    generation: Option<u64>,
    target: Option<String>,
    pub json: String,
    pub shared: Option<(String, Vec<String>)>,
    pub session: Option<Session>,
    pub renew_failed: bool,
    pub avatars: Option<Vec<String>>,
    pub lane: Option<LaneKind>,
    pub catalog: bool,
    pub revert: Option<(String, teams_core::outbox::OutboxKind)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LaneKind {
    Sidebar,
    Messages,
    Reactions,
    Settings,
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

pub fn inspector_open(s: &App) -> bool {
    enabled() && s.kernel.slots.get(&TEAMS).inspector_visible.unwrap_or_else(|| !crate::flag("--no-teams-inspector"))
}

pub fn toggle_inspector(s: &mut App, _tx: &mut Tx) {
    let open = inspector_open(s);
    s.kernel.slots.get_mut(&TEAMS).inspector_visible = Some(!open);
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

const PHOTO_DIR: &str = "\0teams-photo:";
const AVATAR: TextStyle = TextStyle::new(9.0, 530.0).lh(16.0);

fn initials(name: &str) -> String {
    name.split_whitespace().filter_map(|part| part.chars().next()).take(2).flat_map(char::to_uppercase).collect()
}

fn person_photo_key(person_id: &str) -> Option<String> {
    teams_core::client::oid_of(person_id).map(|oid| format!("photo:{oid}"))
}

fn is_self_person(own_id: &str, own_name: &str, person: &Person) -> bool {
    let own_oid = teams_core::client::oid_of(own_id);
    if let Some(own) = own_oid {
        return teams_core::client::oid_of(&person.id).as_deref() == Some(own.as_str());
    }
    (!own_id.is_empty() && (person.id == own_id || person.id.ends_with(own_id))) || (!own_name.is_empty() && person.name == own_name)
}

fn chat_avatar_key(chat: &Chat, own_id: &str, own_name: &str) -> Option<String> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut others: Vec<(String, String)> = Vec::new();
    for person in &chat.members {
        if is_self_person(own_id, own_name, person) {
            continue;
        }
        let Some(oid) = teams_core::client::oid_of(&person.id) else {
            continue;
        };
        if seen.insert(oid.clone()) {
            others.push((oid, person.name.clone()));
        }
    }
    let named: Vec<(String, String)> = others.iter().filter(|(_, name)| !name.is_empty()).cloned().collect();
    if named.len() >= 2 {
        return Some(format!("groupphoto:{}", teams_core::client::merged_users_json(&named)));
    }
    others.into_iter().next().map(|(oid, _)| format!("photo:{oid}"))
}

fn photo_scope(session: Option<&Session>) -> String {
    session.map(|s| teams_core::cache::digest_of(&[&s.tenant_id, &s.account_id])).unwrap_or_default()
}

fn synthetic_photos_dir() -> Option<std::path::PathBuf> {
    std::env::var_os("OPENTEAMS_RUNE_SYNTHETIC_PHOTOS").map(std::path::PathBuf::from)
}

fn photo_source_enabled() -> bool {
    !crate::headless() || synthetic_photos_dir().is_some()
}

fn synthetic_photo(dir: &std::path::Path, key: &str) -> Result<Vec<u8>, String> {
    let map: serde_json::Map<String, serde_json::Value> = std::fs::read(dir.join("photos.json"))
        .ok()
        .and_then(|body| serde_json::from_slice(&body).ok())
        .unwrap_or_default();
    let name = map.get(key).and_then(|value| value.as_str()).ok_or_else(|| "photo HTTP 404".to_string())?;
    let bytes = std::fs::read(dir.join(name)).map_err(|e| e.to_string())?;
    if !image_magic_ok(&bytes) {
        return Err("Invalid photo".into());
    }
    Ok(bytes)
}

fn photo_bytes(session: Option<&Session>, key: &str) -> Result<Vec<u8>, String> {
    if let Some(dir) = synthetic_photos_dir() {
        return synthetic_photo(&dir, key);
    }
    let session = session.ok_or("Signed out")?;
    let bytes = if let Some(oid) = key.strip_prefix("photo:") {
        teams_core::client::fetch_profile_photo(session, oid)?
    } else {
        teams_core::client::fetch_group_photo(session, key.strip_prefix("groupphoto:").ok_or("Invalid photo")?)?
    };
    if !image_magic_ok(&bytes) {
        return Err("Invalid photo".into());
    }
    Ok(bytes)
}

fn fetch_photo(state: &Arc<Mutex<ImageFetchState>>, scope: &str, key: &str) -> Result<Vec<u8>, String> {
    let (session, cache, wanted) = {
        let guard = state.lock().unwrap_or_else(|e| e.into_inner());
        let now = teams_core::avatars::now_secs();
        let wanted = teams_core::avatars::needs_fetch(&guard.index, key, now) && !guard.claims.is_claimed(key);
        (guard.session.clone(), guard.cache.clone(), wanted)
    };
    if scope != photo_scope(session.as_ref()) {
        return Err("Account changed".into());
    }
    if wanted && photo_source_enabled() {
        let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
        if !guard.queue.iter().any(|queued| queued == key) {
            guard.queue.push(key.to_string());
        }
    }
    let cached = cache.as_ref().and_then(|c| c.load_image(key)).filter(|bytes| image_magic_ok(bytes));
    cached.ok_or_else(|| {
        if photo_source_enabled() { "Photo queued".to_string() } else { "No cached photo".to_string() }
    })
}

fn start_avatar_pump(s: &mut App) {
    let (state, keys, tx) = {
        let slot = s.kernel.slots.get_mut(&TEAMS);
        if slot.avatars_pumping {
            return;
        }
        let Some(state) = slot.image_state.clone() else { return };
        let keys = {
            let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
            std::mem::take(&mut guard.queue)
        };
        if keys.is_empty() {
            return;
        }
        let Some(tx) = slot.tx.clone() else { return };
        slot.avatars_pumping = true;
        (state, keys, tx)
    };
    std::thread::spawn(move || {
        let landed = pump_avatars(&state, &keys);
        let _ = tx.send(TeamsUpdate { avatars: Some(landed), ..Default::default() });
    });
}

fn pump_avatars(state: &Arc<Mutex<ImageFetchState>>, keys: &[String]) -> Vec<String> {
    let (session, cache, planned) = {
        let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
        let now = teams_core::avatars::now_secs();
        let planned = teams_core::avatars::plan(&guard.index, keys, now, &guard.claims);
        (guard.session.clone(), guard.cache.clone(), planned)
    };
    let Some(cache) = cache else {
        release_claims(state, &planned);
        return Vec::new();
    };
    let mut index = state.lock().unwrap_or_else(|e| e.into_inner()).index.clone();
    let now = teams_core::avatars::now_secs();
    let mut landed: Vec<String> = Vec::new();
    for chunk in teams_core::avatars::chunks(planned.clone()) {
        let workers = if chunk.iter().all(|key| teams_core::avatars::is_group_key(key)) {
            teams_core::avatars::GROUP_CONCURRENCY
        } else {
            8
        };
        for group in chunk.chunks(workers) {
            let results: Vec<(String, Result<Vec<u8>, String>)> = std::thread::scope(|scope| {
                let handles: Vec<_> = group
                    .iter()
                    .map(|key| {
                        let session = session.clone();
                        let key = key.clone();
                        scope.spawn(move || {
                            let bytes = photo_bytes(session.as_ref(), &key);
                            (key, bytes)
                        })
                    })
                    .collect();
                handles.into_iter().filter_map(|handle| handle.join().ok()).collect()
            });
            for (key, result) in results {
                match result {
                    Ok(bytes) => match cache.save_image(&key, &bytes) {
                        Ok(()) => {
                            teams_core::avatars::record_success(&mut index, &key, now);
                            landed.push(key);
                        }
                        Err(_) => teams_core::avatars::record_failure(&mut index, &key, now),
                    },
                    Err(_) => teams_core::avatars::record_failure(&mut index, &key, now),
                }
            }
        }
    }
    let _ = teams_core::avatars::save_index(&cache, &index);
    state.lock().unwrap_or_else(|e| e.into_inner()).index = index;
    release_claims(state, &planned);
    landed
}

fn release_claims(state: &Arc<Mutex<ImageFetchState>>, keys: &[String]) {
    let guard = state.lock().unwrap_or_else(|e| e.into_inner());
    for key in keys {
        guard.claims.release(key);
    }
}

fn avatar(s: &App, p: &Pal, key: Option<&str>, name: &str, size: f32) -> El {
    if let Some(key) = key {
        let scope = photo_scope(s.kernel.slots.get(&TEAMS).session.as_ref());
        let directory = format!("{PHOTO_DIR}{scope}:{key}");
        if let Some(image) = s.composer_ext.attach.store.markdown.image(Some(&directory), "avatar.jpg")
            && image.is_ready()
            && image.error().is_none()
            && image.size().is_some_and(|[w, h]| w > 0 && h > 0)
        {
            return el().size(size, size).min_w(size).min_h(size).radius(size / 2.0).label("Profile photo").pixels_fit(image.pixels(), rune::SurfaceFit::Fit);
        }
    }
    let font = if size <= 16.0 { AVATAR } else { TextStyle::new(size * 0.45, 530.0).lh(size) };
    el()
        .size(size, size)
        .radius(size / 2.0)
        .center()
        .fill(p.info.alpha(0.14))
        .child(text(initials(name)).font(font).color(p.info))
}

pub fn chat_avatar(s: &App, p: &Pal, sid: &str, title: &str) -> El {
    let key = s.fixture_run.fixture["teams"]["chats"][sid]["photoKey"].as_str();
    avatar(s, p, key, title, 16.0)
}

pub fn photo_version(s: &App) -> u64 {
    if enabled() { s.composer_ext.attach.store.markdown.version() } else { 0 }
}

fn emoji_prose(md: &str) -> String {
    if md.is_ascii() { return md.to_owned(); }
    teams_core::emoji::map_prose(md, |key, _| format!(":{key}:"))
}

fn shortcode_keys(md: &str) -> Vec<String> {
    let bytes = md.as_bytes();
    let name = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'+' | b'-');
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(off) = bytes.get(i..).and_then(|rest| rest.iter().position(|&b| b == b':')) {
        let open = i + off;
        let len = bytes[open + 1..].iter().take_while(|&&b| name(b)).count();
        let close = open + 1 + len;
        if len > 0 && bytes.get(close) == Some(&b':') {
            out.push(md[open + 1..close].to_string());
            i = close + 1;
        } else {
            i = open + 1;
        }
    }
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
            Block::Para(t) => push_block(&mut md, &emoji_prose(&t), false),
            Block::Item(t) => {
                let numbered = t.split_once(". ").is_some_and(|(head, _)| !head.is_empty() && head.bytes().all(|b| b.is_ascii_digit()));
                let text = if numbered { t } else { format!("- {t}") };
                push_block(&mut md, &emoji_prose(&text), true);
            }
            Block::Quote(t) => {
                has_quote = true;
                let text: Vec<String> = t.lines().map(|line| format!("> {line}")).collect();
                push_block(&mut md, &emoji_prose(&text.join("\n")), false);
            }
            Block::Code(t) => push_block(&mut md, &format!("```\n{}\n```", t.trim_end_matches('\n')), false),
            Block::Image(url) => {
                let dest = if url.contains([' ', '(', ')']) { format!("<{url}>") } else { url.clone() };
                push_block(&mut md, &format!("![image]({dest})"), false);
            }
        }
    }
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
    md.trim().to_string()
}

fn glyph_key(glyph: &str) -> Option<String> {
    let mut found = None;
    let mapped = teams_core::emoji::map_prose(glyph, |key, _| {
        found = Some(key.to_string());
        String::new()
    });
    mapped.is_empty().then_some(found).flatten()
}

fn jumbo_row(s: &App, p: &Pal, id: &str, items: &[serde_json::Value]) -> El {
    let mut strip = row().key(format!("teams-jumbo-{id}")).gap(4.0).py(2.0);
    for (index, item) in items.iter().enumerate() {
        let loaded = item["url"].as_str().and_then(|url| s.composer_ext.attach.store.markdown.read_image(None, url).ok().flatten());
        let face = match loaded {
            Some(img) if img.is_ready() && img.error().is_none() => {
                el().key(format!("teams-jumbo-item-{id}-{index}")).size(50.0, 50.0).pixels_fit(img.pixels(), rune::SurfaceFit::Fit)
            }
            _ => text(item["glyph"].as_str().unwrap_or_default().to_owned())
                .key(format!("teams-jumbo-glyph-{id}-{index}"))
                .font(TextStyle::new(40.0, 400.0))
                .color(p.text),
        };
        strip = strip.child(face);
    }
    strip
}

pub fn pack_face(s: &App, key: &str, size: f32, p: &Pal) -> El {
    let url = teams_core::emoji::artwork(key).unwrap_or_else(|| teams_core::emoji::cdn_url(key));
    match s.composer_ext.attach.store.markdown.read_image(None, &url) {
        Ok(Some(img)) if img.is_ready() && img.error().is_none() => el().size(size, size).pixels_fit(img.pixels(), rune::SurfaceFit::Fit),
        _ => text(key.to_owned()).font(CAPTION).color(p.muted).w(size).truncate(),
    }
}

fn reaction_metadata(message: &Message, chat: &Chat, own_id: &str) -> Vec<serde_json::Value> {
    let props = message.properties.as_deref().and_then(|raw| serde_json::from_str::<serde_json::Value>(raw).ok()).unwrap_or_default();
    let normalize = |id: &str| id.trim_start_matches("8:orgid:").to_ascii_lowercase();
    message.reactions.iter().map(|reaction| {
        let mut names = Vec::new();
        let mut users = std::collections::HashSet::new();
        let mut mine = false;
        for source in [&props["emotions"], &props["reactions"]] {
            let entries = source.as_array().into_iter().flatten().filter(|item| item["key"] == reaction.key || item["type"] == reaction.key)
                .chain(source.get(&reaction.key));
            for entry in entries {
                let people = entry["users"].as_array().or_else(|| entry.as_array()).map(Vec::as_slice).unwrap_or_else(|| std::slice::from_ref(entry));
                for person in people {
                    let Some(id) = person["mri"].as_str().or_else(|| person["userId"].as_str()).or_else(|| person.as_str()).filter(|id| !id.is_empty()) else { continue };
                    let key = normalize(id);
                    if !users.insert(key.clone()) { continue; }
                    if key == normalize(own_id) {
                        mine = true;
                    } else if let Some(name) = chat.members.iter().find(|m| normalize(&m.id) == key).map(|m| m.name.as_str())
                        .filter(|name| !name.is_empty()).or_else(|| person["displayName"].as_str()) {
                        names.push(name);
                    }
                }
            }
        }
        serde_json::json!({"key": reaction.key, "count": users.len().max(reaction.count as usize), "mine": mine, "names": names})
    }).collect()
}

fn own_reaction(meta: &serde_json::Value, key: &str) -> bool {
    meta["reactions"].as_array().into_iter().flatten().any(|r| r["key"] == key && r["mine"] == true)
}

fn toggle_reaction(s: &mut App, msg_id: &str, key: &str, mine: bool) {
    let active_sid = match &*s.route {
        crate::Route::Session { id, .. } => id.clone(),
        _ => return,
    };
    let (session, chat_id, added) = {
        let slot = s.kernel.slots.get_mut(&TEAMS);
        let entry = slot.local_reactions.entry((msg_id.to_string(), key.to_string())).or_insert(mine);
        *entry = !*entry;
        let added = *entry;
        slot.reaction_version = slot.reaction_version.wrapping_add(1);
        if added {
            teams_core::recent_emoji::record_use(&mut slot.recent_emoji, key);
            if let Some(cache) = slot.cache.clone() {
                let _ = teams_core::recent_emoji::save(&cache, &slot.recent_emoji);
            }
        }
        (slot.session.clone(), slot.chat_by_session.get(&active_sid).cloned(), added)
    };
    let (Some(session), Some(chat_id)) = (session, chat_id) else {
        return;
    };
    let msg_id = msg_id.to_string();
    let key = key.to_string();
    std::thread::spawn(move || {
        if added {
            let _ = teams_core::client::set_reaction(&session, &chat_id, &msg_id, &key);
        } else {
            let _ = teams_core::client::remove_reaction(&session, &chat_id, &msg_id, &key);
        }
    });
}

fn reaction_strip(s: &App, p: &Pal, id: &str, meta: &serde_json::Value) -> Option<El> {
    let msg_id = meta["messageId"].as_str().filter(|m| !m.is_empty())?;
    let local = &s.kernel.slots.get(&TEAMS).local_reactions;
    let mut counts: Vec<(String, usize, bool)> = Vec::new();
    if let Some(arr) = meta["reactions"].as_array() {
        for item in arr {
            let Some(k) = item["key"].as_str() else { continue };
            let base = item["count"].as_u64().unwrap_or(0) as usize;
            let mine = item["mine"] == true;
            let active = local.get(&(msg_id.to_string(), k.to_string())).copied().unwrap_or(mine);
            let total = base.saturating_sub(usize::from(mine)) + usize::from(active);
            if total > 0 {
                counts.push((k.to_string(), total, active));
            }
        }
    }
    for ((m, k), &active) in local {
        if m == msg_id && active && !counts.iter().any(|(ek, _, _)| ek == k) {
            counts.push((k.clone(), 1, true));
        }
    }
    if counts.is_empty() {
        return None;
    }
    let mut strip = row().key(format!("teams-reactions-{id}")).center_y().gap(4.0).wrap();
    for (rkey, count, active) in counts {
        let mid_owned = msg_id.to_string();
        let rk_owned = rkey.clone();
        let image = teams_core::emoji::artwork(&rkey)
            .or_else(|| teams_core::emoji::is_pack_key(&rkey).then(|| teams_core::emoji::cdn_url(&rkey)))
            .and_then(|url| s.composer_ext.attach.store.markdown.image(None, &url))
            .filter(|img| img.is_ready() && img.error().is_none());
        let glyph = match image {
            Some(img) => el().size(16.0, 16.0).pixels_fit(img.pixels(), rune::SurfaceFit::Fill),
            None => text(rkey.clone()).font(CAPTION).color(p.muted),
        };
        let mine = own_reaction(meta, &rkey);
        let mut people = Vec::new();
        if active { people.push("You".to_owned()); }
        if let Some(item) = meta["reactions"].as_array().into_iter().flatten().find(|r| r["key"] == rkey) {
            people.extend(item["names"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(str::to_owned)));
        }
        if people.is_empty() {
            people.push(format!("{count} reacted"));
        } else if people.len() < count {
            people.push(format!("{} more", count - people.len()));
        }
        let fill = if active { p.info.alpha(0.15) } else { p.layer2 };
        strip = strip.child(
            row()
                .key(format!("teams-pill-{id}-{rkey}"))
                .role("button")
                .label(format!("Toggle {rkey} reaction ({count})"))
                .help(format!("{rkey}: {}", people.join(", ")))
                .border(1.0, if active { p.info } else { p.info.alpha(0.0) })
                .center_y()
                .gap(4.0)
                .px(7.0)
                .py(2.0)
                .radius(10.0)
                .fill(fill)
                .on_press(move |s: &mut App, _tx: &mut Tx| {
                    toggle_reaction(s, &mid_owned, &rk_owned, mine);
                })
                .child(glyph)
                .child(text(count.to_string()).font(CAPTION).color(p.text)),
        );
    }
    Some(strip)
}

fn quick_reactions(s: &App, p: &Pal, id: &str, msg_id: &str) -> El {
    let slot = s.kernel.slots.get(&TEAMS);
    let local = &slot.local_reactions;
    let mut strip = row().key(format!("teams-quick-{id}")).center_y().gap(1.0)
        .px(4.0).py(3.0).radius(15.0).fill(p.bg_base).elevate(p.raised);
    for rkey in teams_core::recent_emoji::quick_reactions(&slot.recent_emoji) {
        let mid_owned = msg_id.to_string();
        let rk_owned = rkey.clone();
        let mine = own_reaction(&s.fixture_run.fixture["teams"]["messages"][id], &rkey);
        let active = local.get(&(msg_id.to_string(), rkey.clone())).copied().unwrap_or(mine);
        strip = strip.child(
            row()
                .key(format!("teams-react-{id}-{rkey}"))
                .role("button")
                .label(format!("React {rkey}"))
                .px(3.0)
                .py(2.0)
                .radius(8.0)
                .fill(if active { p.info.alpha(0.18) } else { p.layer1 })
                .hover(p.hover)
                .on_press(move |s: &mut App, _tx: &mut Tx| {
                    toggle_reaction(s, &mid_owned, &rk_owned, mine);
                })
                .child(pack_face(s, &rkey, 28.0, p)),
        );
    }
    strip
}

fn date_divider_label(ms: i64, now_ms: i64) -> String {
    let msg_day = teams_core::client::local_day(ms as u64);
    let today = teams_core::client::local_day(now_ms as u64);
    if msg_day == today {
        "Today".to_string()
    } else if msg_day == today - 1 {
        "Yesterday".to_string()
    } else {
        date::format(Style::MonthDayYear, opencode_ui::style::moment(rune::LocalTime::at(ms)))
    }
}

fn date_divider(p: &Pal, id: &str, meta: &serde_json::Value) -> Option<El> {
    if meta["newDay"] != true {
        return None;
    }
    let ms = meta["at"].as_i64().filter(|v| *v > 0)?;
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(ms);
    let label = date_divider_label(ms, now_ms);
    Some(
        row()
            .key(format!("teams-date-divider-{id}"))
            .w_full()
            .py(6.0)
            .gap(10.0)
            .center_y()
            .child(el().h(1.0).grow(1.0).fill(p.layer1))
            .child(
                row()
                    .px(10.0)
                    .py(2.0)
                    .radius(999.0)
                    .fill(p.layer1)
                    .child(text(label).key(format!("teams-date-label-{id}")).font(CAPTION).color(p.muted)),
            )
            .child(el().h(1.0).grow(1.0).fill(p.layer1)),
    )
}

fn unread_divider(s: &App, p: &Pal, id: &str) -> Option<El> {
    let sid = active_session_id(s)?;
    let count = unread_count(s, sid);
    if count == 0 {
        return None;
    }
    let incoming = s.fixture_run.fixture["teams"]["chats"][sid]["incomingIds"].as_array()?;
    if incoming.is_empty() {
        return None;
    }
    let idx = incoming.len().saturating_sub(count);
    if incoming.get(idx).and_then(|v| v.as_str()) != Some(id) {
        return None;
    }
    let sid_owned = sid.to_string();
    Some(
        row()
            .key(format!("teams-unread-divider-{id}"))
            .w_full()
            .py(6.0)
            .gap(10.0)
            .center_y()
            .child(el().h(1.0).grow(1.0).fill(p.danger.alpha(0.55)))
            .child(
                row()
                    .key("teams-unread-divider-pill")
                    .role("button")
                    .label("Mark as read")
                    .px(10.0)
                    .py(2.0)
                    .radius(999.0)
                    .fill(p.danger.alpha(0.14))
                    .hover(p.danger.alpha(0.24))
                    .on_press(move |s: &mut App, tx: &mut Tx| {
                        mark_read(s, &sid_owned);
                        tx.instant();
                    })
                    .child(text("New").key(format!("teams-unread-label-{id}")).font(CAPTION).color(p.danger)),
            )
            .child(el().h(1.0).grow(1.0).fill(p.danger.alpha(0.55))),
    )
}

fn message_menu(s: &App, p: &Pal, id: &str, incoming: Option<&str>, edited: Option<&str>) -> (El, impl Fn(&mut App, rune::PointerPress, &mut Tx) + use<>) {
    let meta = &s.fixture_run.fixture["teams"]["messages"][id];
    let mut menu = Menu::new("Message actions").above().align(Align::End).min_width(160.0);
    menu = menu.item(Item::new("copy", "Copy message").icon(&ic::OUTLINE_COPY));
    if meta["messageId"].as_str().is_some_and(|mid| !mid.is_empty()) {
        menu = menu.item(Item::new("reply", "Reply").icon(&ic::OUTLINE_UNDO))
            .item(Item::new("pin", if is_message_pinned(s, meta) { "Unpin" } else { "Pin" }));
        if incoming.is_none() {
            menu = menu.separator().item(Item::new("edit", "Edit").icon(&ic::EDIT))
                .item(Item::new("delete", "Delete").icon(&ic::OUTLINE_TRASH).danger(true));
        }
    }
    let copy_text = edited.or(incoming).or_else(|| meta["preview"].as_str()).unwrap_or_default().to_owned();
    let key = format!("teams-menu-{id}");
    let open = s.popup.open_at(&key);
    let id = id.to_owned();
    let session = active_session_id(s).map(str::to_owned);
    let pick = move |s: &mut App, picked: Option<&str>, tx: &mut Tx| {
        if active_session_id(s) == session.as_deref() && let Some(action) = picked {
            run_message_action(s, &id, action, copy_text.clone(), tx);
        }
    };
    let context_menu = menu.clone();
    let context_pick = pick.clone();
    let button = session_view::timeline::user_menu_button(p, key.clone(), "Message actions", open)
        .child(rune::icon(&ic::CHEVRON_DOWN, 16.0).color(p.icon_muted))
        .menu_button(key.clone(), move |s: &mut App, tx: &mut Tx| {
            crate::popup::open_drawn(s, menu.clone(), key.clone(), tx, pick.clone());
        });
    (button, move |s, press, tx| {
        crate::popup::open(s, context_menu.clone(), press, tx, context_pick.clone());
    })
}

fn run_message_action(s: &mut App, id: &str, action: &str, copy_text: String, tx: &mut Tx) {
    let Some(sid) = active_session_id(s).map(str::to_owned) else { return };
    let meta = &s.fixture_run.fixture["teams"]["messages"][id];
    let msg_id = meta["messageId"].as_str().unwrap_or_default();
    let mid_owned = msg_id.to_owned();
    match action {
        "reply" => {
            let quote = teams_core::client::ReplyQuote {
                message_id: msg_id.to_string(),
                sender_id: meta["senderId"].as_str().unwrap_or("").to_string(),
                sender_name: meta["sender"].as_str().unwrap_or("Unknown").to_string(),
                arrival_ms: meta["at"].as_i64().unwrap_or(0),
                preview: meta["preview"].as_str().unwrap_or("").to_string(),
            };
            s.kernel.slots.get_mut(&TEAMS).reply_to = Some((sid, quote));
        }
        "pin" => {
            let next_pinned = !is_message_pinned(s, meta);
            let (session, chat_id) = {
                let slot = s.kernel.slots.get_mut(&TEAMS);
                slot.pinned_overrides.insert(mid_owned.clone(), next_pinned);
                slot.reaction_version = slot.reaction_version.wrapping_add(1);
                (slot.session.clone(), slot.chat_by_session.get(&sid).cloned())
            };
            if let (Some(session), Some(chat_id)) = (session, chat_id) {
                let m = mid_owned;
                std::thread::spawn(move || {
                    let _ = teams_core::client::set_pinned(&session, &chat_id, &m, next_pinned);
                });
            }
            tx.instant();
        }
        "copy" => {
            let id_owned = id.to_owned();
            tx.copy(copy_text);
            let slot = s.kernel.slots.get_mut(&TEAMS);
            slot.copied_message = Some(id_owned);
            slot.reaction_version = slot.reaction_version.wrapping_add(1);
            tx.instant();
        }
        "edit" => {
            let orig = copy_text;
            let arrival = meta["arrival"].as_str().unwrap_or_default().to_owned();
            {
                let slot = s.kernel.slots.get_mut(&TEAMS);
                slot.reply_to = None;
                slot.editing = Some((sid, mid_owned, orig.clone(), arrival.clone()));
            }
            let len = orig.len();
            s.composer.text = orig;
            s.composer.set_selection(len, len);
        }
        "delete" => {
            let (session, cache, tx, chat_id) = {
                let slot = s.kernel.slots.get_mut(&TEAMS);
                if slot.editing.as_ref().is_some_and(|(_, m, _, _)| m == &mid_owned) {
                    slot.editing = None;
                }
                (
                    slot.session.clone(),
                    slot.cache.clone(),
                    slot.tx.clone(),
                    slot.chat_by_session.get(&sid).cloned(),
                )
            };
            if let Some(record_id) = msg_id.strip_prefix("outbox") {
                if let Some(cache) = &cache {
                    let _ = teams_core::outbox::remove(cache, record_id);
                }
                if let Some(chat_id) = &chat_id {
                    push_transcript(s, chat_id);
                }
                return;
            }
            if let (Some(session), Some(cache), Some(tx), Some(chat_id)) = (session, cache, tx, chat_id) {
                let now = teams_core::client::now_ms();
                let record = teams_core::outbox::OutboxRecord {
                    id: teams_core::outbox::new_id(now),
                    chat_id,
                    kind: teams_core::outbox::OutboxKind::Delete,
                    message_id: mid_owned.clone(),
                    text: String::new(),
                    arrival: teams_core::client::iso_now(),
                    reply: None,
                    mentions: Vec::new(),
                    state: teams_core::outbox::OutboxState::Sending,
                    attempts: 0,
                    last_error: None,
                    created_at: now,
                    client_id: String::new(),
                };
                if teams_core::outbox::upsert(&cache, record.clone()).is_ok() {
                    let slot = s.kernel.slots.get_mut(&TEAMS);
                    slot.deleted_ids.insert(mid_owned.clone());
                    slot.reaction_version = slot.reaction_version.wrapping_add(1);
                    std::thread::spawn(move || deliver_outbox(session, cache, tx, record));
                }
            }
        }
        _ => {}
    }
}

pub(crate) fn message_surface(s: &App, p: &Pal, id: &str, incoming: Option<&str>, body: El) -> El {
    let meta = &s.fixture_run.fixture["teams"]["messages"][id];
    if !meta.is_object() {
        return match incoming {
            Some(source) => col().child(body).children(session_view::timeline::default_user_menu(s, p, id, source)),
            None => col()
                .key("teams-outgoing")
                .shrink()
                .gap(4.0)
                .child(body)
                .child(text("Sent").key(format!("teams-receipt-{id}")).font(CAPTION).color(p.muted)),
        };
    }
    let at = meta["at"].as_i64().filter(|ms| *ms > 0).map(|ms| opencode_ui::style::moment(rune::LocalTime::at(ms)));
    let style = Style::Time;
    let stamp = at.map(|m| text(date::format(style, m)).key("teams-time").font(CAPTION).color(p.muted));
    let msg_id_str = meta["messageId"].as_str().filter(|m| !m.is_empty());
    let (is_deleted, edited_body) = {
        let slot = s.kernel.slots.get(&TEAMS);
        (
            msg_id_str.is_some_and(|m| slot.deleted_ids.contains(m)),
            msg_id_str.and_then(|m| slot.edited_text.get(m).cloned()),
        )
    };
    let reactions_row = if is_deleted { None } else { reaction_strip(s, p, id, meta) };
    let cards_row = if is_deleted { None } else { attachment_and_link_cards(p, id, meta) };
    let is_pinned = !is_deleted && is_message_pinned(s, meta);
    let pinned_tag = is_pinned.then(|| text("Pinned").key(format!("teams-pinned-badge-{id}")).font(CAPTION).color(p.info));
    let is_copied = !is_deleted && s.kernel.slots.get(&TEAMS).copied_message.as_deref() == Some(id);
    let copied_tag = is_copied.then(|| {
        row()
            .key(format!("teams-copied-badge-{id}"))
            .px(6.0)
            .py(1.0)
            .radius(999.0)
            .fill(p.info.alpha(0.16))
            .child(text("Copied").font(CAPTION).color(p.info))
    });
    let compact = is_compact_density(s);
    let divider = date_divider(p, id, meta);
    let (button, context) = message_menu(s, p, id, incoming, edited_body.as_deref());
    let actions = row()
        .key(format!("teams-actions-{id}"))
        .center_y()
        .gap(2.0)
        .child(button);
    let mine = incoming.is_none();
    let floating = msg_id_str.filter(|_| !is_deleted).map(|mid| {
        opencode_ui::style::hover_reveal(quick_reactions(s, p, id, mid).pin(None, Some(-30.0), Some(0.0), None))
            .group_motion(rune::Curve::linear(0.15), rune::Curve::linear(0.08))
    });
    let highlighted = s.kernel.slots.get(&TEAMS).highlighted_message.as_deref() == Some(id);
    let highlight_tag = highlighted.then(|| text("Match").key(format!("teams-search-highlight-{id}")).font(CAPTION).color(p.info));
    let edited_tag = edited_body.as_ref().map(|_| text("(edited)").key(format!("teams-edited-{id}")).font(CAPTION).color(p.muted));
    let receipt = (mine && !is_deleted).then(|| {
        let (label, color, reveal) = match meta["receipt"].as_str() {
            Some("seen") => ("Seen", p.info, true),
            Some("failed") => ("Failed", p.danger, false),
            Some("sending") => ("Sending", p.muted, false),
            _ => ("Sent", p.muted, true),
        };
        let tag = text(label).key(format!("teams-receipt-{id}")).font(CAPTION).color(color);
        if reveal { opencode_ui::style::hover_reveal(tag) } else { tag }
    });
    let body = if is_deleted {
        text("This message has been deleted").key(format!("teams-deleted-{id}")).font(CAPTION).color(p.muted)
    } else if let Some(value) = edited_body {
        text(value).key(format!("teams-edited-body-{id}")).font(BODY).color(p.text)
    } else if let Some(items) = meta["jumbo"].as_array().filter(|items| !items.is_empty()) {
        jumbo_row(s, p, id, items)
    } else {
        body
    };
    let sender = meta["sender"].as_str().map(str::trim).filter(|s| !s.is_empty()).unwrap_or("Unknown");
    let key = meta["senderId"].as_str().and_then(person_photo_key);
    let u_divider = if mine { None } else { unread_divider(s, p, id) };
    let stacked = meta["stacked"] == true && u_divider.is_none() && divider.is_none();
    let size = if compact { 22.0 } else { 30.0 };
    let avatar = if stacked { el().w(size) } else { avatar(s, p, key.as_deref(), sender, size).key("teams-avatar") };
    let header = row().key("teams-sender").center_y().gap(if compact { 5.0 } else { 8.0 }).wrap()
        .children((!stacked).then(|| text(sender.to_owned()).font(BODY_MED).color(p.text).shrink().truncate())).children(stamp)
        .children(copied_tag)
        .children(pinned_tag)
        .children(highlight_tag)
        .children(edited_tag).children(receipt)
        .children((!is_deleted).then(|| opencode_ui::style::hover_reveal(actions)));
    let bubble = col().grow(1.0).key(if mine { "teams-outgoing" } else { "teams-incoming" }).min_w(0.0).shrink().gap(if compact { 2.0 } else { 5.0 }).px(if compact { 8.0 } else { 12.0 }).py(if stacked { 1.0 } else if compact { 4.0 } else { 9.0 })
        .corners(if compact { [3.0, 8.0, 8.0, 8.0] } else { [3.0, 12.0, 12.0, 12.0] }).fill(if highlighted { p.info.alpha(0.14) } else { p.bg_base.alpha(0.0) }).hover(p.hover).hover_group_focus()
        .child(if stacked { opencode_ui::style::hover_reveal(header.pin(None, Some(0.0), Some(0.0), None)) } else { header }).child(body).children(cards_row).children(reactions_row).children(floating);
    let bubble = if is_deleted { bubble } else { bubble.on_secondary_press(context) };
    let inc_row = row().w_full().child(row().w_frac(0.86).gap(if compact { 6.0 } else { 9.0 }).child(avatar).child(bubble));

    if divider.is_some() || u_divider.is_some() {
        return col()
            .w_full()
            .gap(if compact { 3.0 } else { 6.0 })
            .children(divider)
            .children(u_divider)
            .child(inc_row);
    }
    inc_row
}

fn url_host(url: &str) -> String {
    let trimmed = url.trim();
    let without_scheme = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or(trimmed);
    let host = without_scheme.split('/').next().unwrap_or("").split(':').next().unwrap_or("");
    host.strip_prefix("www.").unwrap_or(host).to_string()
}

fn file_badge(name: &str, kind: &str) -> String {
    if let Some((_, ext)) = name.rsplit_once('.') {
        let clean: String = ext.chars().filter(|c| c.is_ascii_alphanumeric()).take(5).collect();
        if !clean.is_empty() {
            return clean.to_ascii_uppercase();
        }
    }
    let clean_kind: String = kind.chars().filter(|c| c.is_ascii_alphanumeric()).take(5).collect();
    if !clean_kind.is_empty() {
        return clean_kind.to_ascii_uppercase();
    }
    "FILE".to_string()
}

fn attachment_and_link_cards(p: &Pal, id: &str, meta: &serde_json::Value) -> Option<El> {
    let mut cards: Vec<El> = Vec::new();
    if let Some(attachments) = meta["attachments"].as_array() {
        for (idx, att) in attachments.iter().enumerate() {
            let name = att["name"].as_str().filter(|s| !s.is_empty()).unwrap_or("Shared file").to_string();
            let badge = att["ext"].as_str().filter(|s| !s.is_empty()).unwrap_or("FILE").to_string();
            let host = att["host"].as_str().unwrap_or("");
            let size = att["size"].as_str().unwrap_or("");
            let subtitle = match (host.is_empty(), size.is_empty()) {
                (false, false) => format!("{host} · {size}"),
                (false, true) => host.to_string(),
                (true, false) => size.to_string(),
                (true, true) => "Shared file".to_string(),
            };
            let target_id = id.to_string();
            cards.push(
                row()
                    .key(format!("teams-attachment-{id}-{idx}"))
                    .role("button")
                    .label(format!("Inspect attachment {name}"))
                    .center_y()
                    .gap(8.0)
                    .px(10.0)
                    .py(7.0)
                    .radius(8.0)
                    .fill(p.bg_base)
                    .hover(p.hover)
                    .on_press(move |s: &mut App, tx: &mut Tx| {
                        let slot = s.kernel.slots.get_mut(&TEAMS);
                        slot.inspector_visible = Some(true);
                        slot.inspector_tab = "shared".to_string();
                        slot.highlighted_message = Some(target_id.clone());
                        slot.reaction_version = slot.reaction_version.wrapping_add(1);
                        tx.instant();
                    })
                    .child(
                        row()
                            .key(format!("teams-attachment-badge-{id}-{idx}"))
                            .px(6.0)
                            .py(3.0)
                            .radius(4.0)
                            .fill(p.info.alpha(0.16))
                            .child(text(badge).font(CAPTION).color(p.info)),
                    )
                    .child(
                        col()
                            .grow(1.0)
                            .shrink()
                            .gap(2.0)
                            .child(text(name).font(BODY_MED).color(p.text).truncate())
                            .child(text(subtitle).font(CAPTION).color(p.muted).truncate()),
                    ),
            );
        }
    }
    if let Some(links) = meta["links"].as_array() {
        for (idx, link) in links.iter().enumerate() {
            let title = link["title"].as_str().filter(|s| !s.is_empty()).unwrap_or("Link").to_string();
            let host = link["host"].as_str().filter(|s| !s.is_empty()).unwrap_or("web").to_string();
            let target_id = id.to_string();
            cards.push(
                row()
                    .key(format!("teams-link-card-{id}-{idx}"))
                    .role("button")
                    .label(format!("Inspect link {title}"))
                    .center_y()
                    .gap(8.0)
                    .px(10.0)
                    .py(7.0)
                    .radius(8.0)
                    .fill(p.bg_base)
                    .hover(p.hover)
                    .on_press(move |s: &mut App, tx: &mut Tx| {
                        let slot = s.kernel.slots.get_mut(&TEAMS);
                        slot.inspector_visible = Some(true);
                        slot.inspector_tab = "shared".to_string();
                        slot.highlighted_message = Some(target_id.clone());
                        slot.reaction_version = slot.reaction_version.wrapping_add(1);
                        tx.instant();
                    })
                    .child(el().w(3.0).h(28.0).radius(2.0).fill(p.info))
                    .child(
                        col()
                            .grow(1.0)
                            .shrink()
                            .gap(2.0)
                            .child(text(title).font(BODY_MED).color(p.text).truncate())
                            .child(text(host).font(CAPTION).color(p.muted).truncate()),
                    ),
            );
        }
    }
    if cards.is_empty() {
        return None;
    }
    Some(col().key(format!("teams-cards-{id}")).gap(6.0).pt(4.0).children(cards))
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
    let mut headers = serde_json::Map::new();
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
        let mut people_ids: serde_json::Map<String, serde_json::Value> = serde_json::Map::new();
        let mut search_msgs: Vec<serde_json::Value> = Vec::new();
        let mut shared_items: Vec<serde_json::Value> = Vec::new();
        for member in &chat.members {
            if !member.name.is_empty() && !people.contains(&member.name) {
                people.push(member.name.clone());
            }
            if !member.name.is_empty() && !member.id.is_empty() {
                people_ids.entry(member.name.clone()).or_insert_with(|| serde_json::Value::String(member.id.clone()));
            }
        }
        let raw = messages.get(&chat.id);
        let mut items: Vec<serde_json::Value> = Vec::new();
        if let Some(list) = raw {
            let mut sorted: Vec<&Message> = list.iter().collect();
            sorted.sort_by_key(|m| teams_core::client::arrival_ms(&m.arrival).unwrap_or(0));
            let by_id: HashMap<String, &Message> = sorted.iter().map(|m| (m.id.clone(), *m)).collect();
            let mut previous = None;
            for first in sorted {
                let first_mine = is_mine(first, self_id, self_name);
                let first_ms = teams_core::client::arrival_ms(&first.arrival).unwrap_or(0);
                let first_day = if first_ms > 0 { teams_core::client::local_day(first_ms) } else { i64::MIN };
                let text = body_markdown(first, &by_id);
                if text.is_empty() {
                    continue;
                }
                let at = teams_core::client::arrival_ms(&first.arrival).map(|v| v as i64).unwrap_or(updated);
                let mid = format!("msg_teams{}", &teams_core::cache::digest_of(&[&chat.id, &first.id])[..24]);
                let new_day = previous.map(|(_, _, day)| day) != Some(first_day);
                let stacked = !new_day && !first.sender_id.is_empty() && previous.is_some_and(|(sender, ms, _)| {
                    sender == first.sender_id.as_str() && ms > 0 && first_ms - ms <= 300_000
                });
                previous = Some((first.sender_id.as_str(), first_ms, first_day));
                let mut emoji: HashMap<String, String> = teams_core::html::inline_emojis(&first.html).into_iter()
                    .filter(|(_, url)| teams_core::client::media_access(url).is_ok()).collect();
                for key in shortcode_keys(&text) {
                    if let Some(url) = teams_core::emoji::artwork(&key) {
                        emoji.entry(key).or_insert(url);
                    }
                }
                let preview: String = teams_core::html::one_line(&text).chars().take(120).collect();
                let reactions_meta = reaction_metadata(first, chat, self_id);
                let mut attachments_meta: Vec<serde_json::Value> = Vec::new();
                for att in &first.attachments {
                    if att.name.is_empty() && att.url.is_empty() {
                        continue;
                    }
                    let name = if att.name.is_empty() { "Shared file".to_string() } else { att.name.clone() };
                    let ext = file_badge(&name, &att.kind);
                    let host = url_host(&att.url);
                    attachments_meta.push(serde_json::json!({
                        "name": name,
                        "url": att.url,
                        "size": att.size,
                        "ext": ext,
                        "host": host
                    }));
                    shared_items.push(serde_json::json!({
                        "kind": "file",
                        "title": name,
                        "url": att.url,
                        "ext": ext,
                        "host": host,
                        "size": att.size,
                        "by": first.sender_name,
                        "messageId": mid
                    }));
                }
                let mut links_meta: Vec<serde_json::Value> = Vec::new();
                for link in &first.links {
                    if link.url.is_empty() {
                        continue;
                    }
                    let host = url_host(&link.url);
                    let title = if link.text.trim().is_empty() {
                        if host.is_empty() { link.url.clone() } else { host.clone() }
                    } else {
                        link.text.trim().to_string()
                    };
                    links_meta.push(serde_json::json!({
                        "title": title,
                        "url": link.url,
                        "host": host
                    }));
                    shared_items.push(serde_json::json!({
                        "kind": "link",
                        "title": title,
                        "url": link.url,
                        "ext": "LINK",
                        "host": host,
                        "by": first.sender_name,
                        "messageId": mid
                    }));
                }
                let read_horizon_ms = teams_core::client::arrival_ms(&chat.read_horizon).unwrap_or(0);
                let receipt = if !first_mine {
                    ""
                } else if !first.delivery.is_empty() {
                    first.delivery.as_str()
                } else if read_horizon_ms > 0 && first_ms > 0 && first_ms <= read_horizon_ms {
                    "seen"
                } else {
                    "sent"
                };
                let jumbo_meta: Vec<serde_json::Value> = teams_core::jumbo::detect(&first.html)
                    .map(|items| {
                        items
                            .iter()
                            .map(|item| {
                                let key = item.id.clone().or_else(|| glyph_key(&item.glyph));
                                let url = key
                                    .as_deref()
                                    .and_then(|key| emoji.get(key).cloned())
                                    .or_else(|| key.as_deref().and_then(teams_core::emoji::artwork));
                                serde_json::json!({"glyph": item.glyph, "url": url})
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                headers.insert(mid.clone(), serde_json::json!({
                    "sender": first.sender_name,
                    "senderId": first.sender_id,
                    "messageId": first.id,
                    "arrival": first.arrival,
                    "preview": preview,
                    "at": first_ms,
                    "newDay": new_day,
                    "stacked": stacked,
                    "emoji": emoji,
                    "jumbo": jumbo_meta,
                    "reactions": reactions_meta,
                    "attachments": attachments_meta,
                    "links": links_meta,
                    "pinned": first.pinned,
                    "receipt": receipt
                }));
                if first_mine {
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
            let mid = format!("msg_teams{}", &teams_core::cache::digest_of(&[&chat.id, "preview"])[..24]);
            headers.insert(mid.clone(), serde_json::json!({"sender": sender, "at": teams_core::client::arrival_ms(&chat.ts), "newDay": true}));
            search_msgs.push(serde_json::json!({"id": mid, "text": chat.preview, "sender": sender}));
            items.push(serde_json::json!({
                "id": mid,
                "type": "assistant",
                "agent": "build",
                "model": {"id": "teams-chat", "providerID": "teams", "variant": ""},
                "content": [{"type": "text", "text": chat.preview}],
                "time": {"created": updated, "completed": updated + 5_000}
            }));
        }
        for item in &items {
            if let Some(mid) = item["id"].as_str() {
                let text = item["content"]
                    .as_str()
                    .map(str::to_string)
                    .or_else(|| {
                        item["content"]
                            .as_array()
                            .and_then(|arr| arr.iter().find_map(|c| c["text"].as_str()))
                            .map(str::to_string)
                    })
                    .unwrap_or_default();
                let clean = text.trim().to_string();
                if !clean.is_empty() && !search_msgs.iter().any(|m| m["id"].as_str() == Some(mid)) {
                    search_msgs.push(serde_json::json!({"id": mid, "text": clean}));
                }
            }
        }
        let incoming_ids: Vec<String> = items
            .iter()
            .filter(|it| it["type"].as_str() == Some("assistant"))
            .filter_map(|it| it["id"].as_str().map(str::to_string))
            .collect();
        out_messages.insert(sid.clone(), serde_json::Value::Array(items));
        let unread_count = if chat.unread_count > 0 { chat.unread_count } else if chat.unread { 1 } else { 0 };
        teams_ext.insert(
            sid.clone(),
            serde_json::json!({
                "people": people,
                "peopleIds": people_ids,
                "messages": search_msgs,
                "shared": shared_items,
                "incomingIds": incoming_ids,
                "unread": chat.unread || unread_count > 0,
                "unreadCount": unread_count,
                "muted": chat.muted,
                "pinned": chat.pinned,
                "presence": chat.presence,
                "typing": chat.typing,
                "photoKey": chat_avatar_key(chat, self_id, self_name)
            }),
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
        "teams": {"chats": teams_ext, "messages": headers, "mapping": chat_by_session}
    });
    (root.to_string(), chat_by_session)
}

fn fixture_from_cache(cache: &Cache, session: Option<&Session>, selected: Option<&str>) -> Option<(String, HashMap<String, String>)> {
    let chats = cache.load_chats();
    if chats.is_empty() {
        return None;
    }
    let folders = cache.load_folders();
    let mut messages: HashMap<String, Vec<Message>> = HashMap::new();
    if let Some(chat) = selected.map_or_else(|| chats.first(), |id| chats.iter().find(|c| c.id == id)) {
        let list = cache.load_messages(&chat.id);
        if !list.is_empty() {
            messages.insert(chat.id.clone(), list);
        }
    }
    if let Some(session) = session {
        append_pending(cache, session, &mut messages);
    }
    let (name, id) = session
        .map(|s| (s.display_name.clone(), s.account_id.clone()))
        .unwrap_or_default();
    Some(fixture_json(&chats, &folders, &messages, &name, &id))
}

fn append_pending(cache: &Cache, session: &Session, messages: &mut HashMap<String, Vec<Message>>) {
    let records = teams_core::outbox::load(cache);
    for record in records.iter().filter(|record| record.kind == teams_core::outbox::OutboxKind::Send) {
        let pending = teams_core::outbox::pending_messages(std::slice::from_ref(record), &record.chat_id, session);
        messages.entry(record.chat_id.clone()).or_default().extend(pending);
    }
}

fn fixture_with_pending(
    cache: &Cache,
    session: &Session,
    chats: &[Chat],
    folders: &[Folder],
    messages: &HashMap<String, Vec<Message>>,
) -> (String, HashMap<String, String>) {
    let mut merged = messages.clone();
    append_pending(cache, session, &mut merged);
    fixture_json(chats, folders, &merged, &session.display_name, &session.account_id)
}

fn synthetic_outbound_failure(attempt: u32) -> Option<String> {
    let raw = std::env::var_os("OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND_FAIL")?.to_string_lossy().to_string();
    let (error, count) = match raw.split_once('|') {
        Some((error, count)) => (error.to_string(), count.parse::<u32>().ok()),
        None => (raw, None),
    };
    if error.is_empty() || count.is_some_and(|limit| attempt >= limit) {
        return None;
    }
    Some(error)
}

fn retry_delay_ms(attempts: u32) -> Option<i64> {
    if synthetic_teams_dir().is_some()
        && let Some(ms) = std::env::var_os("OPENTEAMS_RUNE_SYNTHETIC_OUTBOX_BACKOFF_MS")
            .and_then(|value| value.to_string_lossy().parse::<i64>().ok())
    {
        return (attempts < teams_core::outbox::MAX_ATTEMPTS).then_some(ms);
    }
    teams_core::outbox::backoff_ms(attempts)
}

fn append_sent(cache: &Cache, session: &Session, record: &teams_core::outbox::OutboxRecord) {
    let Some(mut message) = teams_core::outbox::pending_messages(std::slice::from_ref(record), &record.chat_id, session)
        .into_iter()
        .next()
    else {
        return;
    };
    message.id = format!("sent{}", record.id);
    message.delivery = String::new();
    let mut list = cache.load_messages(&record.chat_id);
    list.push(message);
    let _ = cache.save_messages(&record.chat_id, &list);
}

fn reload_messages(session: &Session, cache: &Cache, chat_id: &str) {
    if synthetic_teams_dir().is_some() {
        return;
    }
    if let Ok((messages, _)) = HttpTeamsRead::new(session.clone()).messages(chat_id, None) {
        let _ = cache.save_messages(chat_id, &messages);
    }
}

fn finish_outbox(
    session: &Session,
    cache: &Cache,
    tx: &Sender<TeamsUpdate>,
    record: &teams_core::outbox::OutboxRecord,
    failed: bool,
) {
    if record.kind == teams_core::outbox::OutboxKind::Send {
        if synthetic_teams_dir().is_some() {
            append_sent(cache, session, record);
        } else {
            reload_messages(session, cache, &record.chat_id);
        }
    }
    let revert = failed.then(|| (record.message_id.clone(), record.kind));
    if let Some((json, _)) = fixture_from_cache(cache, Some(session), Some(&record.chat_id)) {
        let _ = tx.send(TeamsUpdate { target: Some(record.chat_id.clone()), json, revert, ..Default::default() });
    } else if revert.is_some() {
        let _ = tx.send(TeamsUpdate { revert, ..Default::default() });
    }
}

fn deliver_outbox(
    session: Session,
    cache: Cache,
    tx: Sender<TeamsUpdate>,
    record: teams_core::outbox::OutboxRecord,
) {
    let own = format!("8:orgid:{}", session.account_id);
    let mut attempts = record.attempts;
    loop {
        if !teams_core::outbox::contains(&cache, &record.id) {
            return;
        }
        if record.kind == teams_core::outbox::OutboxKind::Send
            && teams_core::outbox::duplicate_message_id(&record, &cache.load_messages(&record.chat_id), &own).is_some()
        {
            let _ = teams_core::outbox::remove(&cache, &record.id);
            finish_outbox(&session, &cache, &tx, &record, false);
            return;
        }
        let outcome = match synthetic_outbound_failure(attempts) {
            Some(error) => Err(error),
            None => teams_core::outbox::deliver(&session, &record),
        };
        match outcome {
            Ok(()) => {
                let _ = teams_core::outbox::remove(&cache, &record.id);
                finish_outbox(&session, &cache, &tx, &record, false);
                return;
            }
            Err(error) => {
                if teams_core::outbox::is_permanent(&error) {
                    let _ = teams_core::outbox::mark_failed(&cache, &record.id, &error);
                    finish_outbox(&session, &cache, &tx, &record, true);
                    return;
                }
                attempts = attempts.saturating_add(1);
                let _ = teams_core::outbox::mark_attempt(&cache, &record.id);
                match retry_delay_ms(attempts) {
                    Some(delay) if delay > 0 => std::thread::sleep(Duration::from_millis(delay as u64)),
                    Some(_) => {}
                    None => {
                        let _ = teams_core::outbox::mark_failed(&cache, &record.id, &error);
                        finish_outbox(&session, &cache, &tx, &record, true);
                        return;
                    }
                }
            }
        }
    }
}

fn pump_outbox(session: Session, cache: Cache, tx: Sender<TeamsUpdate>) {
    for record in teams_core::outbox::load(&cache) {
        if record.state == teams_core::outbox::OutboxState::Sending {
            deliver_outbox(session.clone(), cache.clone(), tx.clone(), record);
        }
    }
}

fn push_transcript(s: &App, chat_id: &str) {
    let slot = s.kernel.slots.get(&TEAMS);
    if let (Some(session), Some(cache), Some(tx)) = (slot.session.clone(), slot.cache.clone(), slot.tx.clone())
        && let Some((json, _)) = fixture_from_cache(&cache, Some(&session), Some(chat_id))
    {
        let _ = tx.send(TeamsUpdate { target: Some(chat_id.to_string()), json, ..Default::default() });
    }
}

fn fetch_sidebar(session: &Session, cache: &Cache) -> Result<(Vec<Chat>, Vec<Folder>), String> {
    if let Some(dir) = synthetic_teams_dir() {
        return Ok(synthetic_sidebar(&dir, cache));
    }
    let client = HttpTeamsRead::new(session.clone());
    let (mut chats, _) = client.chats(None)?;
    let folders = client.folders()?;
    for chat in chats.iter_mut() {
        chat.folder_id = folders
            .iter()
            .find(|f| f.chat_ids.contains(&chat.id))
            .map(|f| f.id.clone());
    }
    let _ = cache.save_chats(&chats);
    let _ = cache.save_folders(&folders);
    Ok((chats, folders))
}

fn fetch_messages(session: &Session, cache: &Cache, chat_id: &str) -> Result<Vec<Message>, String> {
    if let Some(dir) = synthetic_teams_dir() {
        return Ok(synthetic_messages(&dir, cache, chat_id));
    }
    let client = HttpTeamsRead::new(session.clone());
    let (messages, _) = client.messages(chat_id, None)?;
    let _ = cache.save_messages(chat_id, &messages);
    Ok(messages)
}

fn mark_read_after(session: &Session, cache: &Cache, chat_id: &str, messages: &[Message]) {
    if synthetic_teams_dir().is_some() {
        return;
    }
    let mut chats = cache.load_chats();
    let Some(chat) = chats.iter_mut().find(|chat| chat.id == chat_id) else {
        return;
    };
    if !chat.unread {
        return;
    }
    let Some(latest) = messages.iter().max_by_key(|m| teams_core::client::arrival_ms(&m.arrival).unwrap_or(0)) else {
        return;
    };
    if HttpTeamsRead::new(session.clone()).mark_read(chat_id, latest).is_ok() {
        chat.unread = false;
        chat.unread_count = 0;
        let _ = cache.save_chats(&chats);
    }
}

fn shared_for_chat(session: &Session, chat_id: &str) -> Option<(String, Vec<String>)> {
    let items = teams_core::client::shared_items(session, chat_id).ok()?;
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
    Some((session_id_for(chat_id), lines))
}

fn run_lane<T>(
    session: &Session,
    cache: &Cache,
    lane: impl Fn(&Session, &Cache) -> Result<T, String>,
) -> Result<(T, Option<Session>), String> {
    match lane(session, cache) {
        Ok(value) => Ok((value, None)),
        Err(e) if e.contains("HTTP 401") || e.contains("HTTP 403") => match teams_core::client::renew_session(session) {
            Ok(renewed) => {
                let _ = teams_core::keychain::save_session(&renewed);
                match lane(&renewed, cache) {
                    Ok(value) => Ok((value, Some(renewed))),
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
                TeamsUpdate { session: Some(renewed), ..Default::default() }
            }
            Err(_) => TeamsUpdate { renew_failed: true, ..Default::default() },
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
    let synthetic = synthetic_teams_dir().is_some();
    let session = if synthetic {
        Some(synthetic_session())
    } else if crate::headless() {
        None
    } else {
        teams_core::keychain::load_session().filter(|s| s.is_signed_in())
    };
    let (json, mapping, live_session, cache, auth_failed) = match session {
        Some(sess) => {
            let cache = Cache::for_session(&sess.account_id, &sess.tenant_id);
            rune::marks::mark("teams.fixture.cache");
            match fixture_from_cache(&cache, Some(&sess), None) {
                Some((json, mapping)) => (Some(json), mapping, Some(sess), cache, false),
                None => {
                    let (json, mapping) = fixture_json(&[], &[], &HashMap::new(), &sess.display_name, &sess.account_id);
                    (Some(json), mapping, Some(sess), cache, false)
                }
            }
        }
        None => {
            let cache = Cache::unpartitioned();
            match fixture_from_cache(&cache, None, None) {
                Some((json, mapping)) => (Some(json), mapping, None, cache, false),
                None => (None, HashMap::new(), None, cache, false),
            }
        }
    };
    rune::marks::mark("teams.fixture.catalog");
    let (tx, rx) = channel();
    let renew_at_startup = !synthetic
        && live_session
            .as_ref()
            .is_some_and(|sess| !auth_failed && teams_core::client::proactive_renew_due(sess, teams_core::client::now_epoch_secs()));
    {
        let slot = app.kernel.slots.get_mut(&TEAMS);
        slot.session = live_session.clone();
        slot.cache = Some(cache.clone());
        slot.tx = Some(tx.clone());
        slot.rx = Some(rx);
        slot.chat_by_session = mapping;
        slot.recent_emoji = teams_core::recent_emoji::load(&cache);
        if live_session.is_some() {
            slot.lanes.sidebar.force();
            slot.lanes.messages.force();
            slot.lanes.reactions.force();
            slot.lanes.settings.force();
        }
        slot.auth_failed = auth_failed;
        slot.next_renew_at = if live_session.is_some() && !auth_failed {
            Some(Instant::now() + Duration::from_secs(45 * 60))
        } else {
            None
        };
        slot.renewing = renew_at_startup;
    }
    if let Some(sess) = live_session.clone() {
        let pump_tx = tx.clone();
        std::thread::spawn(move || pump_outbox(sess, cache, pump_tx));
    }
    if renew_at_startup {
        if let Some(sess) = live_session {
            spawn_renew(sess, tx);
        }
    }
    rune::marks::mark("teams.fixture.ready");
    if synthetic
        && let Some(json) = &json
    {
        let sessions = serde_json::from_str::<serde_json::Value>(json)
            .ok()
            .and_then(|v| v["sessions"].as_array().map(|items| items.len()))
            .unwrap_or(0);
        println!("teams-fixture\t{sessions}");
    }
    json
}

fn adopt_session(s: &mut App, sess: Session, via_sheet: bool) -> bool {
    let _ = teams_core::keychain::save_session(&sess);
    teams_core::signin::silent_stop();
    let cache = Cache::for_session(&sess.account_id, &sess.tenant_id);
    let cached = fixture_from_cache(&cache, Some(&sess), None);
    let pump_tx = {
        let slot = s.kernel.slots.get_mut(&TEAMS);
        slot.session = Some(sess.clone());
        slot.cache = Some(cache.clone());
        slot.selected_chat = None;
        slot.generation += 1;
        slot.history = None;
        slot.auth_failed = false;
        slot.silent_running = false;
        slot.next_renew_at = Some(Instant::now() + Duration::from_secs(45 * 60));
        slot.recent_emoji = teams_core::recent_emoji::load(&cache);
        slot.lanes.sidebar.force();
        slot.lanes.messages.force();
        slot.lanes.reactions.force();
        slot.lanes.settings.force();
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
        slot.tx.clone()
    };
    if let Some((json, _)) = cached {
        s.load_fixture(&json);
    }
    if let Some(tx) = pump_tx {
        let session = sess.clone();
        std::thread::spawn(move || pump_outbox(session, cache, tx));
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

fn merge_chat(s: &mut App, json: &str, target: Option<&str>, catalog: bool) -> bool {
    use opencode_kit::model;
    let Ok((mut data, transcripts)) = model::parse_fixture_json(json) else { return false };
    let selected = target.map(session_id_for);
    if catalog {
        let mut sessions = model::parse_sessions(&data["sessions"]);
        let ids: std::collections::HashSet<_> = sessions.iter().map(|v| v.id.clone()).collect();
        sessions.extend(std::mem::take(&mut *s.sessions).into_iter().filter(|v| !ids.contains(&v.id)));
        *s.sessions = sessions;
        let mut projects = model::parse_projects(&data["projects"]);
        let ids: std::collections::HashSet<_> = projects.iter().map(|v| v.id.clone()).collect();
        projects.extend(std::mem::take(&mut *s.projects).into_iter().filter(|v| !ids.contains(&v.id)));
        *s.projects = projects;
        if let Some(mapping) = data["teams"]["mapping"].as_object() {
            s.kernel.slots.get_mut(&TEAMS).chat_by_session.extend(mapping.iter().filter_map(|(k,v)| Some((k.clone(), v.as_str()?.to_owned()))));
        }
    }
    for (sid, messages) in transcripts {
        if !messages.is_empty() && (selected.as_ref() == Some(&sid) || (catalog && s.transcripts.get(&sid).is_none())) {
            s.transcripts.insert(sid.clone(), model::Transcript::new(sid, messages));
        }
    }
    let mut emoji_urls: Vec<String> = Vec::new();
    for key in ["messages", "chats"] {
        if let Some(values) = data["teams"][key].take().as_object() {
            let dest = &mut s.fixture_run.fixture["teams"][key];
            if !dest.is_object() { *dest = serde_json::json!({}); }
            for (id, value) in values {
                if key == "messages" && let Some(emoji) = value["emoji"].as_object() {
                    emoji_urls.extend(emoji.values().filter_map(|url| url.as_str().map(str::to_owned)));
                }
                if key == "messages" || selected.as_ref() == Some(id) || dest.get(id).is_none() {
                    dest[id] = value.clone();
                }
            }
        }
    }
    let store = &s.composer_ext.attach.store.markdown;
    for url in emoji_urls {
        let _ = store.read_image(None, &url);
    }
    true
}

pub fn poll(s: &mut App, _now: f64, _tx: &mut Tx) -> bool {
    if !enabled() || (crate::headless() && synthetic_teams_dir().is_none()) {
        return false;
    }
    start_avatar_pump(s);
    let draft_changed = sync_draft(s);
    let changed = poll_chat(s) || draft_changed;
    if synthetic_teams_dir().is_some() {
        _tx.wake_after(Duration::from_millis(40));
    }
    changed
}

fn poll_chat(s: &mut App) -> bool {
    let active = match &*s.route {
        crate::Route::Session { id, .. } => s.kernel.slots.get(&TEAMS).chat_by_session.get(id.as_str()).cloned(),
        _ => None,
    };
    let (update, switched, generation, cached) = {
        let slot = s.kernel.slots.get_mut(&TEAMS);
        let switched = slot.selected_chat != active;
        if switched {
            slot.selected_chat = active.clone();
            slot.generation += 1;
            slot.history = None;
            slot.lanes.messages.force();
            slot.lanes.reactions.force();
            if let (Some(cache), Some(id)) = (slot.cache.clone(), active.clone()) {
                let (send, recv) = channel();
                slot.history = Some(recv);
                let session = slot.session.clone();
                std::thread::spawn(move || {
                    let chats = cache.load_chats();
                    let Some(chat) = chats.into_iter().find(|c| c.id == id) else { return };
                    let list = cache.load_messages(&id);
                    if list.is_empty() { return; }
                    let (name, account) = session.as_ref().map(|s| (s.display_name.as_str(), s.account_id.as_str())).unwrap_or_default();
                    let mut messages = HashMap::from([(id.clone(), list)]);
                    if let Some(session) = &session {
                        append_pending(&cache, session, &mut messages);
                    }
                    let (json, _) = fixture_json(&[chat], &[], &messages, name, account);
                    let _ = send.send(json);
                });
            }
        }
        let cached = slot.history.take().and_then(|rx| match rx.try_recv() {
            Ok(json) => Some(json),
            Err(std::sync::mpsc::TryRecvError::Empty) => { slot.history = Some(rx); None }
            Err(_) => None,
        });
        let update = slot.rx.as_ref().and_then(|rx| rx.try_recv().ok());
        if let Some(u) = &update {
            if let Some(lane) = u.lane {
                match lane {
                    LaneKind::Sidebar => slot.lanes.sidebar.finish(),
                    LaneKind::Messages => slot.lanes.messages.finish(),
                    LaneKind::Reactions => slot.lanes.reactions.finish(),
                    LaneKind::Settings => slot.lanes.settings.finish(),
                }
            }
            if u.session.is_some() || u.renew_failed { slot.renewing = false; }
        }
        (update, switched, slot.generation, cached)
    };
    if let Some(update) = update {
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
            if update.generation.is_none_or(|g| g == generation) && let Some((sid, lines)) = &update.shared {
                slot.shared_lines.insert(sid.clone(), lines.clone());
            }
            if let Some((message_id, kind)) = &update.revert {
                match kind {
                    teams_core::outbox::OutboxKind::Edit => {
                        slot.edited_text.remove(message_id);
                    }
                    teams_core::outbox::OutboxKind::Delete => {
                        slot.deleted_ids.remove(message_id);
                    }
                    teams_core::outbox::OutboxKind::Send => {}
                }
                slot.reaction_version = slot.reaction_version.wrapping_add(1);
            }
        }
        if update.session.is_some() { sync_image_state(s); }
        if let Some(landed) = &update.avatars {
            let scope = photo_scope(s.kernel.slots.get(&TEAMS).session.as_ref());
            let store = &s.composer_ext.attach.store.markdown;
            for key in landed {
                store.forget(Some(&format!("{PHOTO_DIR}{scope}:{key}")), "avatar.jpg");
            }
            s.kernel.slots.get_mut(&TEAMS).avatars_pumping = false;
            install_image_fetch(s);
        }
        if !update.json.is_empty() && (update.catalog || update.target == active) && update.generation.is_none_or(|g| g == generation) {
            rune::marks::mark("teams.fetch.merged");
            s.kernel.slots.get_mut(&TEAMS).history = None;
            let merged = merge_chat(s, &update.json, active.as_deref(), true);
            if merged
                && synthetic_teams_dir().is_some()
                && !matches!(&*s.route, crate::Route::Session { .. })
                && let Some(sid) = serde_json::from_str::<serde_json::Value>(&update.json).ok().and_then(|v| v["tabs"][0].as_str().map(str::to_owned))
            {
                *s.route = crate::Route::here(sid);
            }
            return merged;
        }
    }
    if cached.is_some() {
        rune::marks::mark("teams.history.cached");
    }
    let changed = cached.is_some_and(|json| merge_chat(s, &json, active.as_deref(), false)) | drive_auth(s);
    let (session, cache, selected, tx, sidebar_due, messages_due, reactions_due, settings_due) = {
        let slot = s.kernel.slots.get_mut(&TEAMS);
        let route_chat = match &*s.route {
            crate::Route::Session { id, .. } => slot.chat_by_session.get(id.as_str()).cloned(),
            _ => None,
        };
        let live = slot.session.is_some() && slot.tx.is_some();
        let sidebar_due = live && slot.lanes.sidebar.due();
        let messages_due = live && route_chat.is_some() && slot.lanes.messages.due() && !slot.lanes.reactions.is_running();
        let reactions_due = live && route_chat.is_some() && slot.lanes.reactions.due() && !slot.lanes.messages.is_running();
        let settings_due = live && slot.lanes.settings.due();
        if sidebar_due {
            slot.lanes.sidebar.start();
        }
        if messages_due {
            slot.lanes.messages.start();
        }
        if reactions_due {
            slot.lanes.reactions.start();
        }
        if settings_due {
            slot.lanes.settings.start();
        }
        (
            slot.session.clone(),
            slot.cache.clone(),
            route_chat,
            slot.tx.clone(),
            sidebar_due,
            messages_due,
            reactions_due,
            settings_due,
        )
    };
    if sidebar_due
        && let (Some(session), Some(cache), Some(tx)) = (session.clone(), cache.clone(), tx.clone())
    {
        std::thread::spawn(move || {
            let update = match run_lane(&session, &cache, fetch_sidebar) {
                Ok(((chats, folders), renewed)) => {
                    let current = renewed.clone().unwrap_or_else(|| session.clone());
                    let (json, _) = fixture_json(&chats, &folders, &HashMap::new(), &current.display_name, &current.account_id);
                    TeamsUpdate { lane: Some(LaneKind::Sidebar), catalog: true, json, session: renewed, ..Default::default() }
                }
                Err(e) => TeamsUpdate {
                    lane: Some(LaneKind::Sidebar),
                    renew_failed: e.contains("401") || e.contains("403") || e.contains("renewal"),
                    ..Default::default()
                },
            };
            let _ = tx.send(update);
        });
    }
    if messages_due
        && let (Some(session), Some(cache), Some(tx), Some(chat_id)) = (session.clone(), cache.clone(), tx.clone(), selected.clone())
    {
        std::thread::spawn(move || {
            let update = match run_lane(&session, &cache, |session, cache| fetch_messages(session, cache, &chat_id)) {
                Ok((messages, renewed)) => {
                    let current = renewed.clone().unwrap_or_else(|| session.clone());
                    mark_read_after(&current, &cache, &chat_id, &messages);
                    let chats = cache.load_chats();
                    let folders = cache.load_folders();
                    let (json, _) = fixture_with_pending(&cache, &current, &chats, &folders, &HashMap::from([(chat_id.clone(), messages)]));
                    TeamsUpdate { lane: Some(LaneKind::Messages), target: Some(chat_id.clone()), json, session: renewed, ..Default::default() }
                }
                Err(e) => TeamsUpdate {
                    lane: Some(LaneKind::Messages),
                    target: Some(chat_id.clone()),
                    renew_failed: e.contains("401") || e.contains("403") || e.contains("renewal"),
                    ..Default::default()
                },
            };
            let _ = tx.send(update);
            if synthetic_teams_dir().is_none()
                && let Some(shared) = shared_for_chat(&session, &chat_id)
            {
                rune::marks::mark("teams.shared.done");
                let _ = tx.send(TeamsUpdate { shared: Some(shared), ..Default::default() });
            }
        });
    }
    if reactions_due
        && let (Some(session), Some(cache), Some(tx), Some(chat_id)) = (session.clone(), cache.clone(), tx.clone(), selected.clone())
    {
        std::thread::spawn(move || {
            let list = cache.load_messages(&chat_id);
            let anchor = list
                .iter()
                .filter_map(|message| teams_core::client::arrival_ms(&message.arrival))
                .max()
                .unwrap_or(0) as i64;
            let updates = teams_core::lanes::reaction_window(&session, &chat_id, anchor, teams_core::lanes::REACTION_PAGE_SIZE);
            let mut merged = list;
            let mut touched = false;
            if let Ok(updates) = updates {
                for update in updates {
                    if let Some(message) = merged.iter_mut().find(|message| message.id == update.message_id) {
                        message.reactions = update.reactions;
                        if update.properties.is_some() {
                            message.properties = update.properties;
                        }
                        touched = true;
                    }
                }
            }
            let update = if touched {
                let _ = cache.save_messages(&chat_id, &merged);
                let chats = cache.load_chats();
                let folders = cache.load_folders();
                let (json, _) = fixture_with_pending(&cache, &session, &chats, &folders, &HashMap::from([(chat_id.clone(), merged)]));
                TeamsUpdate { lane: Some(LaneKind::Reactions), target: Some(chat_id.clone()), json, ..Default::default() }
            } else {
                TeamsUpdate { lane: Some(LaneKind::Reactions), ..Default::default() }
            };
            let _ = tx.send(update);
        });
    }
    if settings_due
        && let (Some(session), Some(cache), Some(tx)) = (session, cache, tx)
    {
        std::thread::spawn(move || {
            let update = match teams_core::lanes::chat_settings(&session) {
                Ok(settings) => {
                    let mut chats = cache.load_chats();
                    let mut touched = false;
                    for chat in chats.iter_mut() {
                        let muted = settings.muted.contains(&chat.id);
                        let pinned = settings.pinned.contains(&chat.id);
                        if !settings.muted.is_empty() && chat.muted != muted {
                            chat.muted = muted;
                            touched = true;
                        }
                        if !settings.pinned.is_empty() && chat.pinned != pinned {
                            chat.pinned = pinned;
                            touched = true;
                        }
                    }
                    if touched {
                        let _ = cache.save_chats(&chats);
                        let folders = cache.load_folders();
                        let (json, _) = fixture_json(&chats, &folders, &HashMap::new(), &session.display_name, &session.account_id);
                        TeamsUpdate { lane: Some(LaneKind::Settings), catalog: true, json, ..Default::default() }
                    } else {
                        TeamsUpdate { lane: Some(LaneKind::Settings), ..Default::default() }
                    }
                }
                Err(e) => TeamsUpdate {
                    lane: Some(LaneKind::Settings),
                    renew_failed: e.contains("401") || e.contains("403"),
                    ..Default::default()
                },
            };
            let _ = tx.send(update);
        });
    }
    changed || switched
}

pub fn unread_version(s: &App) -> u64 {
    s.kernel.slots.get(&TEAMS).unread_version
}

pub fn unread_only(s: &App) -> bool {
    s.kernel.slots.get(&TEAMS).unread_only
}

pub fn sidebar_filter_query(s: &App) -> String {
    s.kernel.slots.get(&TEAMS).sidebar_filter.text.trim().to_ascii_lowercase()
}

pub fn sidebar_chat_matches_filter(s: &App, session_id: &str) -> bool {
    let q = sidebar_filter_query(s);
    if q.is_empty() {
        return true;
    }
    let title = s
        .sessions
        .iter()
        .find(|info| info.id.as_str() == session_id)
        .map(|info| &*info.title)
        .unwrap_or("");
    if title.to_ascii_lowercase().contains(&q) {
        return true;
    }
    let ext = &s.fixture_run.fixture["teams"]["chats"][session_id];
    let ext_title = ext["title"].as_str().unwrap_or("");
    if ext_title.to_ascii_lowercase().contains(&q) {
        return true;
    }
    let preview = ext["preview"].as_str().unwrap_or("");
    preview.to_ascii_lowercase().contains(&q)
}

pub fn sidebar_filter_bar(s: &App, p: &Pal) -> El {
    let query_state = &s.kernel.slots.get(&TEAMS).sidebar_filter;
    let has_text = !query_state.text.is_empty();
    let k = &opencode_ui::palette::kit(p);
    let input = rune_kit::TextInput::new(query_state)
        .placeholder("Filter chats")
        .label("Filter chats")
        .spellcheck(false)
        .width(None)
        .height(26.0)
        .plain()
        .on_edit(|s: &mut App| &mut s.kernel.slots.get_mut(&TEAMS).sidebar_filter)
        .build(k)
        .key("teams-sidebar-filter-input")
        .radius(6.0)
        .fill(p.layer1);
    row()
        .key("teams-sidebar-filter-bar")
        .w_full()
        .px(8.0)
        .pt(6.0)
        .pb(2.0)
        .gap(6.0)
        .center_y()
        .on_key(|s: &mut App, ev: &rune::KeyEvent, tx: &mut Tx| {
            if ev.key == rune::Key::Escape && !s.kernel.slots.get(&TEAMS).sidebar_filter.text.is_empty() {
                let slot = s.kernel.slots.get_mut(&TEAMS);
                slot.sidebar_filter.replace_text("");
                slot.unread_version = slot.unread_version.wrapping_add(1);
                tx.instant();
                return true;
            }
            false
        })
        .child(input.grow(1.0).shrink())
        .children(has_text.then(|| {
            row()
                .key("teams-sidebar-filter-clear")
                .role("button")
                .label("Clear filter")
                .px(6.0)
                .py(3.0)
                .radius(4.0)
                .fill(p.layer1)
                .hover(p.hover)
                .on_press(|s: &mut App, tx: &mut Tx| {
                    let slot = s.kernel.slots.get_mut(&TEAMS);
                    slot.sidebar_filter.replace_text("");
                    slot.unread_version = slot.unread_version.wrapping_add(1);
                    tx.instant();
                })
                .child(text("Clear").font(CAPTION).color(p.muted))
        }))
}

pub fn sidebar_filter_empty(p: &Pal) -> El {
    row()
        .key("teams-sidebar-filter-empty")
        .w_full()
        .px(10.0)
        .py(12.0)
        .justify_center()
        .child(text("No matching chats").font(CAPTION).color(p.muted))
}

pub fn unread_count(s: &App, session_id: &str) -> usize {
    if let Some(&count) = s.kernel.slots.get(&TEAMS).unread_overrides.get(session_id) {
        return count;
    }
    let ext = &s.fixture_run.fixture["teams"]["chats"][session_id];
    let n = ext["unreadCount"].as_u64().unwrap_or(0) as usize;
    if n > 0 {
        n
    } else if ext["unread"].as_bool().unwrap_or(false) {
        1
    } else {
        0
    }
}

pub fn mark_read(s: &mut App, session_id: &str) {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    slot.unread_overrides.insert(session_id.to_string(), 0);
    slot.unread_version = slot.unread_version.wrapping_add(1);
    slot.reaction_version = slot.reaction_version.wrapping_add(1);
}

pub fn toggle_unread(s: &mut App, session_id: &str) {
    let next = if unread_count(s, session_id) > 0 { 0 } else { 1 };
    let slot = s.kernel.slots.get_mut(&TEAMS);
    slot.unread_overrides.insert(session_id.to_string(), next);
    slot.unread_version = slot.unread_version.wrapping_add(1);
    slot.reaction_version = slot.reaction_version.wrapping_add(1);
}

pub fn sidebar_unread_bar(s: &App, p: &Pal) -> El {
    let active = unread_only(s);
    let mut total_unread = 0usize;
    let mut first_unread: Option<String> = None;
    for info in s.sessions.iter() {
        let sid = info.id.to_string();
        if unread_count(s, &sid) > 0 {
            total_unread += 1;
            if first_unread.is_none() {
                first_unread = Some(sid);
            }
        }
    }
    let filter_label = if total_unread > 0 {
        format!("Unread ({total_unread})")
    } else {
        "Unread".to_string()
    };
    let mut bar = row()
        .key("teams-unread-bar")
        .w_full()
        .px(8.0)
        .py(4.0)
        .gap(6.0)
        .center_y()
        .child(
            row()
                .key("teams-unread-filter")
                .role("button")
                .label("Filter unread chats")
                .px(8.0)
                .py(3.0)
                .radius(6.0)
                .fill(if active { p.info.alpha(0.18) } else { p.layer1 })
                .hover(p.hover)
                .on_press(|s: &mut App, tx: &mut Tx| {
                    let slot = s.kernel.slots.get_mut(&TEAMS);
                    slot.unread_only = !slot.unread_only;
                    slot.unread_version = slot.unread_version.wrapping_add(1);
                    tx.instant();
                })
                .child(text(filter_label).font(CAPTION).color(if active { p.info } else { p.text })),
        );
    if let Some(target) = first_unread {
        bar = bar.child(
            row()
                .key("teams-jump-unread")
                .role("button")
                .label("Jump to unread")
                .px(8.0)
                .py(3.0)
                .radius(6.0)
                .fill(p.layer1)
                .hover(p.hover)
                .on_press(move |s: &mut App, tx: &mut Tx| {
                    s.open_mentioned(&target, tx);
                    mark_read(s, &target);
                    tx.instant();
                })
                .child(text("Jump to unread").font(CAPTION).color(p.muted)),
        );
    }
    bar
}

fn is_message_pinned(s: &App, meta: &serde_json::Value) -> bool {
    let slot = s.kernel.slots.get(&TEAMS);
    if let Some(mid) = meta["messageId"].as_str().filter(|m| !m.is_empty()) {
        if let Some(&override_val) = slot.pinned_overrides.get(mid) {
            return override_val;
        }
    }
    meta["pinned"].as_bool().unwrap_or(false)
}

pub fn pinned_banner(s: &App, p: &Pal, session_id: &str) -> Option<El> {
    if !enabled() {
        return None;
    }
    let slot = s.kernel.slots.get(&TEAMS);
    let transcript = s.transcripts.get(session_id)?;
    let mut pinned_list: Vec<(String, String, String)> = Vec::new();
    for item in &transcript.messages {
        let row_id = match item {
            opencode_kit::model::Message::User { id, .. } => id.as_str(),
            opencode_kit::model::Message::Assistant(a) => a.id.as_str(),
            _ => continue,
        };
        let meta = &s.fixture_run.fixture["teams"]["messages"][row_id];
        if !meta.is_object() {
            continue;
        }
        if let Some(mid) = meta["messageId"].as_str().filter(|m| !m.is_empty()) {
            if slot.deleted_ids.contains(mid) {
                continue;
            }
        }
        if !is_message_pinned(s, meta) {
            continue;
        }
        let sender = meta["sender"].as_str().filter(|v| !v.is_empty()).unwrap_or("Message").to_string();
        let preview = meta["preview"].as_str().unwrap_or("").to_string();
        pinned_list.push((row_id.to_string(), sender, preview));
    }
    let count = pinned_list.len();
    let (latest_row_id, sender, preview) = pinned_list.pop()?;
    let label = if preview.is_empty() {
        format!("Pinned ({count}) · {sender}")
    } else {
        format!("Pinned ({count}) · {sender}: {preview}")
    };
    Some(
        row()
            .key("teams-pinned-banner")
            .role("button")
            .label("Jump to pinned message")
            .w_full()
            .px(12.0)
            .py(6.0)
            .gap(8.0)
            .center_y()
            .fill(p.layer1)
            .hover(p.hover)
            .on_press(move |s: &mut App, tx: &mut Tx| {
                let slot = s.kernel.slots.get_mut(&TEAMS);
                slot.highlighted_message = Some(latest_row_id.clone());
                slot.reaction_version = slot.reaction_version.wrapping_add(1);
                tx.instant();
            })
            .child(
                row()
                    .px(6.0)
                    .py(2.0)
                    .radius(4.0)
                    .fill(p.info.alpha(0.16))
                    .child(text("Pinned").font(CAPTION).color(p.info)),
            )
            .child(text(label).font(CAPTION).color(p.text).grow(1.0).shrink().truncate()),
    )
}

fn presence_info(p: &Pal, status: &str) -> Option<(&'static str, rune::Color)> {
    match status.trim().to_ascii_lowercase().as_str() {
        "available" | "online" => Some(("Available", p.success)),
        "busy" => Some(("Busy", p.danger)),
        "dnd" | "donotdisturb" | "do not disturb" => Some(("Do not disturb", p.danger)),
        "away" | "berightback" => Some(("Away", p.warning)),
        "offline" => Some(("Offline", p.muted)),
        _ => None,
    }
}

pub fn sidebar_presence_dot(s: &App, p: &Pal, session_id: &str) -> Option<El> {
    if !enabled() {
        return None;
    }
    let status = s.fixture_run.fixture["teams"]["chats"][session_id]["presence"].as_str()?;
    let (label, color) = presence_info(p, status)?;
    Some(
        el()
            .key(format!("teams-presence-dot-{session_id}"))
            .size(8.0, 8.0)
            .radius(4.0)
            .fill(color)
            .label(label),
    )
}

pub fn header_presence_badge(s: &App, p: &Pal, session_id: &str) -> Option<El> {
    if !enabled() {
        return None;
    }
    let status = s.fixture_run.fixture["teams"]["chats"][session_id]["presence"].as_str()?;
    let (label, color) = presence_info(p, status)?;
    Some(
        row()
            .key("teams-header-presence")
            .center_y()
            .gap(5.0)
            .px(7.0)
            .py(2.0)
            .radius(999.0)
            .fill(p.layer1)
            .child(el().size(7.0, 7.0).radius(3.5).fill(color))
            .child(text(label).font(CAPTION).color(p.muted)),
    )
}

pub fn header_unread_button(s: &App, p: &Pal, session_id: &str) -> El {
    let is_unread = unread_count(s, session_id) > 0;
    let label = if is_unread { "Mark as read" } else { "Mark as unread" };
    let sid = session_id.to_string();
    row()
        .key("teams-toggle-unread")
        .role("button")
        .label(label)
        .px(8.0)
        .py(4.0)
        .radius(6.0)
        .fill(p.layer1)
        .hover(p.hover)
        .on_press(move |s: &mut App, tx: &mut Tx| {
            toggle_unread(s, &sid);
            tx.instant();
        })
        .child(text(label).font(CAPTION).color(p.text))
}

pub fn is_chat_pinned(s: &App, session_id: &str) -> bool {
    if let Some(&pinned) = s.kernel.slots.get(&TEAMS).chat_pinned_overrides.get(session_id) {
        return pinned;
    }
    s.fixture_run.fixture["teams"]["chats"][session_id]["pinned"].as_bool().unwrap_or(false)
}

pub fn is_chat_muted(s: &App, session_id: &str) -> bool {
    if let Some(&muted) = s.kernel.slots.get(&TEAMS).chat_muted_overrides.get(session_id) {
        return muted;
    }
    s.fixture_run.fixture["teams"]["chats"][session_id]["muted"].as_bool().unwrap_or(false)
}

pub fn toggle_chat_pin(s: &mut App, session_id: &str) {
    let next = !is_chat_pinned(s, session_id);
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let chat_id = slot.chat_by_session.get(session_id).cloned().unwrap_or_else(|| session_id.to_string());
    slot.chat_pinned_overrides.insert(session_id.to_string(), next);
    slot.unread_version = slot.unread_version.wrapping_add(1);
    match slot.session.clone() {
        Some(session) => {
            std::thread::spawn(move || {
                let _ = teams_core::lanes::set_chat_setting(&session, &chat_id, teams_core::lanes::ChatSetting::Pinned, next);
            });
        }
        None => {
            let _ = teams_core::client::set_chat_pinned(&chat_id, next);
        }
    }
}

pub fn toggle_chat_mute(s: &mut App, session_id: &str) {
    let next = !is_chat_muted(s, session_id);
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let chat_id = slot.chat_by_session.get(session_id).cloned().unwrap_or_else(|| session_id.to_string());
    slot.chat_muted_overrides.insert(session_id.to_string(), next);
    slot.unread_version = slot.unread_version.wrapping_add(1);
    match slot.session.clone() {
        Some(session) => {
            std::thread::spawn(move || {
                let _ = teams_core::lanes::set_chat_setting(&session, &chat_id, teams_core::lanes::ChatSetting::Muted, next);
            });
        }
        None => {
            let _ = teams_core::client::set_chat_muted(&chat_id, next);
        }
    }
}

pub fn sidebar_muted_badge(s: &App, p: &Pal, session_id: &str) -> Option<El> {
    if !enabled() || !is_chat_muted(s, session_id) {
        return None;
    }
    Some(
        row()
            .key(format!("teams-muted-badge-{session_id}"))
            .px(5.0)
            .py(1.0)
            .radius(999.0)
            .fill(p.layer1)
            .center()
            .child(text("Muted").font(CAPTION).color(p.muted)),
    )
}

pub fn has_draft(s: &App, session_id: &str) -> bool {
    s.kernel.slots.get(&TEAMS).drafts.get(session_id).is_some_and(|d| !d.trim().is_empty())
}

pub fn sync_draft(s: &mut App) -> bool {
    if !enabled() {
        return false;
    }
    let current = active_session_id(s).map(str::to_string);
    let (prev, is_editing) = {
        let slot = s.kernel.slots.get(&TEAMS);
        (slot.active_draft_session.clone(), slot.editing.is_some())
    };
    if is_editing {
        if prev != current {
            s.kernel.slots.get_mut(&TEAMS).active_draft_session = current;
        }
        return false;
    }
    if prev == current {
        let Some(sid) = current else { return false };
        let text_now = s.composer.text.clone();
        let slot = s.kernel.slots.get_mut(&TEAMS);
        if text_now.trim().is_empty() {
            if slot.drafts.remove(&sid).is_some() {
                slot.unread_version = slot.unread_version.wrapping_add(1);
                return true;
            }
            return false;
        }
        let changed = slot.drafts.get(&sid).map(|d| d != &text_now).unwrap_or(true);
        if changed {
            let had = slot.drafts.contains_key(&sid);
            slot.drafts.insert(sid, text_now);
            if !had {
                slot.unread_version = slot.unread_version.wrapping_add(1);
                return true;
            }
        }
        return false;
    }
    let restored = {
        let slot = s.kernel.slots.get_mut(&TEAMS);
        slot.active_draft_session = current.clone();
        current.as_ref().and_then(|sid| slot.drafts.get(sid).cloned()).unwrap_or_default()
    };
    let len = restored.len();
    s.composer.text = restored;
    s.composer.set_selection(len, len);
    true
}

pub fn sidebar_draft_badge(s: &App, p: &Pal, session_id: &str) -> Option<El> {
    if !enabled() || !has_draft(s, session_id) {
        return None;
    }
    Some(
        row()
            .key(format!("teams-draft-badge-{session_id}"))
            .px(5.0)
            .py(1.0)
            .radius(999.0)
            .fill(p.warning.alpha(0.18))
            .center()
            .child(text("Draft").font(CAPTION).color(p.warning)),
    )
}

pub fn header_muted_badge(s: &App, p: &Pal, session_id: &str) -> Option<El> {
    if !enabled() || !is_chat_muted(s, session_id) {
        return None;
    }
    Some(
        row()
            .key("teams-header-muted")
            .center_y()
            .px(7.0)
            .py(2.0)
            .radius(999.0)
            .fill(p.layer1)
            .child(text("Muted").font(CAPTION).color(p.muted)),
    )
}

pub fn header_pin_button(s: &App, p: &Pal, session_id: &str) -> El {
    let pinned = is_chat_pinned(s, session_id);
    let label = if pinned { "Unpin chat" } else { "Pin chat" };
    let sid = session_id.to_string();
    row()
        .key("teams-toggle-pin-chat")
        .role("button")
        .label(label)
        .px(8.0)
        .py(4.0)
        .radius(6.0)
        .fill(if pinned { p.info.alpha(0.16) } else { p.layer1 })
        .hover(p.hover)
        .on_press(move |s: &mut App, tx: &mut Tx| {
            toggle_chat_pin(s, &sid);
            tx.instant();
        })
        .child(text(label).font(CAPTION).color(if pinned { p.info } else { p.text }))
}

pub fn header_mute_button(s: &App, p: &Pal, session_id: &str) -> El {
    let muted = is_chat_muted(s, session_id);
    let label = if muted { "Unmute" } else { "Mute" };
    let sid = session_id.to_string();
    row()
        .key("teams-toggle-mute-chat")
        .role("button")
        .label(label)
        .px(8.0)
        .py(4.0)
        .radius(6.0)
        .fill(p.layer1)
        .hover(p.hover)
        .on_press(move |s: &mut App, tx: &mut Tx| {
            toggle_chat_mute(s, &sid);
            tx.instant();
        })
        .child(text(label).font(CAPTION).color(p.text))
}

pub fn is_compact_density(s: &App) -> bool {
    s.kernel.slots.get(&TEAMS).compact_density
}

pub fn toggle_compact_density(s: &mut App) {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    slot.compact_density = !slot.compact_density;
    slot.reaction_version = slot.reaction_version.wrapping_add(1);
}

pub fn header_density_button(s: &App, p: &Pal) -> El {
    let compact = is_compact_density(s);
    let label = if compact { "Compact" } else { "Comfortable" };
    row()
        .key("teams-toggle-density")
        .role("button")
        .label(label)
        .px(8.0)
        .py(4.0)
        .radius(6.0)
        .fill(if compact { p.info.alpha(0.16) } else { p.layer1 })
        .hover(p.hover)
        .on_press(move |s: &mut App, tx: &mut Tx| {
            toggle_compact_density(s);
            tx.instant();
        })
        .child(text(label).font(CAPTION).color(if compact { p.info } else { p.text }))
}

pub fn reaction_version(s: &App) -> u64 {
    s.kernel.slots.get(&TEAMS).reaction_version.wrapping_add(photo_version(s))
}

fn active_session_id(s: &App) -> Option<&str> {
    match &*s.route {
        crate::Route::Session { id, .. } => Some(id.as_str()),
        _ => None,
    }
}

fn mention_query(s: &App) -> Option<(usize, &str)> {
    let (start, end) = s.composer.range();
    if start != end || s.composer.is_composing() {
        return None;
    }
    let before = s.composer.text.get(..end)?;
    if before.matches('`').count() % 2 != 0 {
        return None;
    }
    let at = before.rfind('@')?;
    if at > 0 && !before[..at].chars().next_back().is_some_and(char::is_whitespace) {
        return None;
    }
    let query = &before[at + 1..];
    if query.contains('\n') || query.contains('`') {
        return None;
    }
    Some((at, query))
}

fn session_people(s: &App, session_id: &str) -> Vec<(String, String)> {
    let ext = &s.fixture_run.fixture["teams"]["chats"][session_id];
    let ids = ext["peopleIds"].as_object();
    ext["people"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str())
        .filter(|name| !name.is_empty())
        .map(|name| {
            let mri = ids
                .and_then(|map| map.get(name))
                .and_then(|v| v.as_str())
                .filter(|id| !id.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| format!("8:orgid:{}", slug(name)));
            (name.to_string(), mri)
        })
        .collect()
}

fn mention_candidates(s: &App, query: &str) -> Vec<(String, String)> {
    let Some(sid) = active_session_id(s) else {
        return Vec::new();
    };
    let needle = query.to_ascii_lowercase();
    session_people(s, sid)
        .into_iter()
        .filter(|(name, _)| needle.is_empty() || name.to_ascii_lowercase().contains(&needle))
        .take(6)
        .collect()
}

fn insert_mention(s: &mut App, tx: &mut Tx, name: &str) {
    let Some((at, _)) = mention_query(s) else {
        return;
    };
    let end = s.composer.range().1;
    s.composer.set_selection(at, end);
    s.composer.insert(&format!("@{name} "));
    s.composer.focused = true;
    {
        let slot = s.kernel.slots.get_mut(&TEAMS);
        slot.mention_index = 0;
        slot.mention_dismissed = None;
    }
    use session_view::composer::ComposerHost as _;
    s.composer_on_change(tx);
}

pub fn mention_key(s: &mut App, ev: &rune::KeyEvent, tx: &mut Tx) -> bool {
    let Some((at, query)) = mention_query(s).map(|(at, q)| (at, q.to_string())) else {
        let slot = s.kernel.slots.get_mut(&TEAMS);
        slot.mention_index = 0;
        slot.mention_dismissed = None;
        return false;
    };
    if s.kernel.slots.get(&TEAMS).mention_dismissed == Some(at) {
        return false;
    }
    let candidates = mention_candidates(s, &query);
    if candidates.is_empty() {
        return false;
    }
    match ev.key {
        rune::Key::Down => {
            let slot = s.kernel.slots.get_mut(&TEAMS);
            slot.mention_index = (slot.mention_index + 1) % candidates.len();
            true
        }
        rune::Key::Up => {
            let slot = s.kernel.slots.get_mut(&TEAMS);
            slot.mention_index = if slot.mention_index == 0 {
                candidates.len() - 1
            } else {
                slot.mention_index - 1
            };
            true
        }
        rune::Key::Enter | rune::Key::Tab if !ev.mods.cmd && !ev.mods.ctrl && !ev.mods.shift && !ev.mods.alt => {
            let idx = s.kernel.slots.get(&TEAMS).mention_index.min(candidates.len() - 1);
            let name = candidates[idx].0.clone();
            insert_mention(s, tx, &name);
            true
        }
        rune::Key::Escape => {
            s.kernel.slots.get_mut(&TEAMS).mention_dismissed = Some(at);
            true
        }
        _ => false,
    }
}

fn shortcut_char(ev: &rune::KeyEvent) -> Option<char> {
    match &ev.key {
        rune::Key::Command(c) => Some(c.to_ascii_lowercase()),
        rune::Key::Text(t) if t.chars().count() == 1 => t.chars().next().map(|c| c.to_ascii_lowercase()),
        _ => None,
    }
}

fn open_search_shortcut(s: &mut App, tx: &mut Tx) -> bool {
    if active_session_id(s).is_none() {
        return false;
    }
    {
        let slot = s.kernel.slots.get_mut(&TEAMS);
        slot.inspector_visible = Some(true);
        slot.inspector_tab = "search".to_string();
        slot.search_query.focused = true;
    }
    tx.focus("teams-search-input", false);
    tx.instant();
    true
}

fn edit_last_own_message(s: &mut App, tx: &mut Tx) -> bool {
    let Some(sid) = active_session_id(s).map(str::to_string) else {
        return false;
    };
    let found = {
        let slot = s.kernel.slots.get(&TEAMS);
        s.transcripts
            .get(&sid)
            .into_iter()
            .flat_map(|t| t.messages.iter().rev())
            .find_map(|item| {
                let id = match item {
                    opencode_kit::model::Message::User { id, .. } => id.as_str(),
                    _ => return None,
                };
                let meta = &s.fixture_run.fixture["teams"]["messages"][id];
                let mid = meta["messageId"].as_str().filter(|m| !m.is_empty())?;
                if slot.deleted_ids.contains(mid) {
                    return None;
                }
                let body = slot
                    .edited_text
                    .get(mid)
                    .cloned()
                    .unwrap_or_else(|| meta["preview"].as_str().unwrap_or("").to_string());
                let arrival = meta["arrival"].as_str().unwrap_or("").to_string();
                Some((mid.to_string(), body, arrival))
            })
    };
    let Some((mid, body, arrival)) = found else {
        return false;
    };
    {
        let slot = s.kernel.slots.get_mut(&TEAMS);
        slot.reply_to = None;
        slot.editing = Some((sid, mid, body.clone(), arrival));
    }
    let len = body.len();
    s.composer.text = body;
    s.composer.set_selection(len, len);
    tx.instant();
    true
}

fn reply_latest_incoming(s: &mut App, tx: &mut Tx) -> bool {
    let Some(sid) = active_session_id(s).map(str::to_string) else {
        return false;
    };
    let found = {
        let slot = s.kernel.slots.get(&TEAMS);
        s.transcripts
            .get(&sid)
            .into_iter()
            .flat_map(|t| t.messages.iter().rev())
            .find_map(|item| {
                let id = match item {
                    opencode_kit::model::Message::Assistant(a) => a.id.as_str(),
                    _ => return None,
                };
                let meta = &s.fixture_run.fixture["teams"]["messages"][id];
                let mid = meta["messageId"].as_str().filter(|m| !m.is_empty())?;
                if slot.deleted_ids.contains(mid) {
                    return None;
                }
                Some(teams_core::client::ReplyQuote {
                    message_id: mid.to_string(),
                    sender_id: meta["senderId"].as_str().unwrap_or("").to_string(),
                    sender_name: meta["sender"].as_str().unwrap_or("Unknown").to_string(),
                    arrival_ms: meta["at"].as_i64().unwrap_or(0),
                    preview: meta["preview"].as_str().unwrap_or("").to_string(),
                })
            })
    };
    let Some(quote) = found else {
        return false;
    };
    {
        let slot = s.kernel.slots.get_mut(&TEAMS);
        slot.editing = None;
        slot.reply_to = Some((sid, quote));
    }
    tx.focus("prompt", false);
    tx.instant();
    true
}

fn cancel_active_state(s: &mut App, tx: &mut Tx) -> bool {
    let mut cleared_edit = false;
    let handled = {
        let slot = s.kernel.slots.get_mut(&TEAMS);
        if slot.editing.is_some() {
            slot.editing = None;
            cleared_edit = true;
            true
        } else if slot.reply_to.is_some() {
            slot.reply_to = None;
            true
        } else if slot.highlighted_message.is_some() {
            slot.highlighted_message = None;
            slot.reaction_version = slot.reaction_version.wrapping_add(1);
            true
        } else {
            false
        }
    };
    if cleared_edit {
        s.composer.text.clear();
        s.composer.set_selection(0, 0);
    }
    if handled {
        tx.instant();
    }
    handled
}

pub fn shortcut_key(s: &mut App, ev: &rune::KeyEvent, tx: &mut Tx) -> bool {
    if !enabled() {
        return false;
    }
    let ch = shortcut_char(ev);
    let primary = matches!(ev.key, rune::Key::Command(_)) || ev.mods.cmd || ev.mods.ctrl;
    if primary && !ev.mods.alt && !ev.mods.shift && ch == Some('f') {
        return open_search_shortcut(s, tx);
    }
    let reply_chord = (primary && ev.mods.shift && !ev.mods.alt && ch == Some('r'))
        || (ev.mods.alt && !ev.mods.cmd && !ev.mods.ctrl && ch == Some('r'));
    if reply_chord {
        return reply_latest_incoming(s, tx);
    }
    if ev.key == rune::Key::Escape && !ev.mods.cmd && !ev.mods.ctrl && !ev.mods.alt && !ev.mods.shift {
        return cancel_active_state(s, tx);
    }
    false
}

pub fn composer_key(s: &mut App, ev: &rune::KeyEvent, tx: &mut Tx) -> bool {
    if !enabled() {
        return false;
    }
    if ev.key == rune::Key::Up
        && !ev.mods.cmd
        && !ev.mods.ctrl
        && !ev.mods.alt
        && !ev.mods.shift
        && s.composer.text.is_empty()
        && !s.composer.is_composing()
    {
        return edit_last_own_message(s, tx);
    }
    emoji_typing_key(s, ev, tx) || shortcut_key(s, ev, tx)
}

fn emoji_typing_key(s: &mut App, ev: &rune::KeyEvent, tx: &mut Tx) -> bool {
    if ev.mods.cmd || ev.mods.ctrl || ev.mods.alt || s.composer.is_composing() {
        return false;
    }
    let (start, end) = s.composer.range();
    if start != end {
        return false;
    }
    let Some(typed) = shortcut_char(ev) else {
        return false;
    };
    let Some(before) = s.composer.text.get(..end) else {
        return false;
    };
    let probe = format!("{before}{typed}");
    let replacement = match typed {
        ':' => teams_core::typing::closing_code(&probe, probe.len())
            .and_then(|(from, to, code)| teams_core::typing::lookup(&code).map(|glyph| (from, to, glyph.to_string()))),
        ' ' => teams_core::typing::smiley_before_space(&probe, probe.len())
            .map(|(from, to, glyph)| (from, to, format!("{glyph} "))),
        _ => None,
    };
    let Some((from, to, text)) = replacement else {
        return false;
    };
    s.composer.set_selection(from, to);
    s.composer.insert(&text);
    {
        use session_view::composer::ComposerHost as _;
        s.composer_on_change(tx);
    }
    true
}

fn mention_popover(s: &App, p: &Pal) -> Option<El> {
    let (at, query) = mention_query(s)?;
    let slot = s.kernel.slots.get(&TEAMS);
    if slot.mention_dismissed == Some(at) {
        return None;
    }
    let candidates = mention_candidates(s, query);
    if candidates.is_empty() {
        return None;
    }
    let selected = slot.mention_index.min(candidates.len() - 1);
    let mut rows: Vec<El> = Vec::with_capacity(candidates.len());
    for (idx, (name, _)) in candidates.into_iter().enumerate() {
        let active = idx == selected;
        let pick_name = name.clone();
        rows.push(
            row()
                .key(format!("teams-mention-{}", slug(&name)))
                .role("button")
                .label(format!("Mention {name}"))
                .w_full()
                .center_y()
                .gap(8.0)
                .px(8.0)
                .py(5.0)
                .radius(4.0)
                .fill(if active { p.hover } else { rune::Color::TRANSPARENT })
                .hover(p.hover)
                .on_press(move |s: &mut App, tx: &mut Tx| {
                    insert_mention(s, tx, &pick_name);
                })
                .child(text(format!("@{name}")).font(CAPTION).color(p.text)),
        );
    }
    Some(
        col()
            .key("teams-mention-popover")
            .w_full()
            .gap(2.0)
            .px(4.0)
            .py(4.0)
            .radius(6.0)
            .fill(p.layer1)
            .children(rows),
    )
}

pub fn reply_banner(s: &App, p: &Pal) -> Option<El> {
    if let Some(popover) = mention_popover(s, p) {
        return Some(popover);
    }
    let active = active_session_id(s)?;
    let slot = s.kernel.slots.get(&TEAMS);
    if let Some((sid, _, _, _)) = &slot.editing {
        if sid == active {
            return Some(
                row()
                    .key("teams-edit-banner")
                    .w_full()
                    .center_y()
                    .gap(8.0)
                    .px(10.0)
                    .py(6.0)
                    .radius(6.0)
                    .fill(p.layer1)
                    .child(text("Editing message").font(CAPTION).color(p.text).grow(1.0).shrink().truncate())
                    .child(
                        row()
                            .key("teams-edit-cancel")
                            .role("button")
                            .label("Cancel edit")
                            .px(6.0)
                            .py(2.0)
                            .radius(4.0)
                            .on_press(|s: &mut App, _tx: &mut Tx| {
                                s.kernel.slots.get_mut(&TEAMS).editing = None;
                                s.composer.text.clear();
                                s.composer.set_selection(0, 0);
                            })
                            .child(text("Cancel").font(CAPTION).color(p.muted)),
                    ),
            );
        }
    }
    if let Some((sid, quote)) = slot.reply_to.as_ref() {
        if sid == active {
            let summary = if quote.preview.is_empty() {
                format!("Replying to {}", quote.sender_name)
            } else {
                format!("Replying to {}: {}", quote.sender_name, quote.preview)
            };
            return Some(
                row()
                    .key("teams-reply-banner")
                    .w_full()
                    .center_y()
                    .gap(8.0)
                    .px(10.0)
                    .py(6.0)
                    .radius(6.0)
                    .fill(p.layer1)
                    .child(text(summary).font(CAPTION).color(p.text).grow(1.0).shrink().truncate())
                    .child(
                        row()
                            .key("teams-reply-cancel")
                            .role("button")
                            .label("Cancel reply")
                            .px(6.0)
                            .py(2.0)
                            .radius(4.0)
                            .on_press(|s: &mut App, _tx: &mut Tx| {
                                s.kernel.slots.get_mut(&TEAMS).reply_to = None;
                            })
                            .child(text("Cancel").font(CAPTION).color(p.muted)),
                    ),
            );
        }
    }
    if !slot.typing_cleared.contains(active) {
        if let Some(who) = s.fixture_run.fixture["teams"]["chats"][active]["typing"]
            .as_str()
            .map(str::trim)
            .filter(|v| !v.is_empty())
        {
            return Some(
                row()
                    .key("teams-typing-indicator")
                    .w_full()
                    .center_y()
                    .gap(6.0)
                    .px(10.0)
                    .py(4.0)
                    .child(el().size(6.0, 6.0).radius(3.0).fill(p.info))
                    .child(text(format!("{who} is typing...")).font(CAPTION).color(p.muted)),
            );
        }
    }
    None
}

pub fn edit_fixture(s: &mut App, session_id: &str, text: &str) -> bool {
    let (session, cache, tx, chat_id, edit) = {
        let slot = s.kernel.slots.get_mut(&TEAMS);
        let edit = match &slot.editing {
            Some((sid, _, _, _)) if sid == session_id => slot.editing.take(),
            _ => None,
        };
        let Some((_, msg_id, _, arrival)) = edit else {
            return false;
        };
        (
            slot.session.clone(),
            slot.cache.clone(),
            slot.tx.clone(),
            slot.chat_by_session.get(session_id).cloned(),
            (msg_id, arrival),
        )
    };
    let (Some(session), Some(cache), Some(tx), Some(chat_id)) = (session, cache, tx, chat_id) else {
        return true;
    };
    let (msg_id, arrival) = edit;
    let now = teams_core::client::now_ms();
    let record = teams_core::outbox::OutboxRecord {
        id: teams_core::outbox::new_id(now),
        chat_id,
        kind: teams_core::outbox::OutboxKind::Edit,
        message_id: msg_id,
        text: text.to_string(),
        arrival,
        reply: None,
        mentions: Vec::new(),
        state: teams_core::outbox::OutboxState::Sending,
        attempts: 0,
        last_error: None,
        created_at: now,
        client_id: String::new(),
    };
    if teams_core::outbox::upsert(&cache, record.clone()).is_ok() {
        let slot = s.kernel.slots.get_mut(&TEAMS);
        slot.edited_text.insert(record.message_id.clone(), text.to_string());
        slot.reaction_version = slot.reaction_version.wrapping_add(1);
        std::thread::spawn(move || deliver_outbox(session, cache, tx, record));
    }
    true
}

pub fn send_fixture(s: &mut App, session_id: &str, text: &str) -> bool {
    let (session, cache, tx, chat_id, reply) = {
        let slot = s.kernel.slots.get_mut(&TEAMS);
        let reply = match &slot.reply_to {
            Some((sid, _)) if sid == session_id => slot.reply_to.take().map(|(_, q)| q),
            _ => None,
        };
        slot.typing_cleared.insert(session_id.to_string());
        if slot.drafts.remove(session_id).is_some() {
            slot.unread_version = slot.unread_version.wrapping_add(1);
        }
        (
            slot.session.clone(),
            slot.cache.clone(),
            slot.tx.clone(),
            slot.chat_by_session.get(session_id).cloned(),
            reply,
        )
    };
    let (Some(session), Some(cache), Some(tx), Some(chat_id)) = (session, cache, tx, chat_id) else {
        return false;
    };
    let mentions: Vec<teams_core::domain::Mention> = session_people(s, session_id)
        .into_iter()
        .filter(|(name, _)| text.contains(&format!("@{name}")))
        .map(|(name, mri)| teams_core::domain::Mention { name, mri })
        .collect();
    let now = teams_core::client::now_ms();
    let record = teams_core::outbox::OutboxRecord {
        id: teams_core::outbox::new_id(now),
        chat_id: chat_id.clone(),
        kind: teams_core::outbox::OutboxKind::Send,
        message_id: String::new(),
        text: text.to_string(),
        arrival: teams_core::client::iso_now(),
        reply,
        mentions,
        state: teams_core::outbox::OutboxState::Sending,
        attempts: 0,
        last_error: None,
        created_at: now,
        client_id: teams_core::client::new_client_message_id(),
    };
    if teams_core::outbox::upsert(&cache, record.clone()).is_err() {
        return false;
    }
    push_transcript(s, &chat_id);
    std::thread::spawn(move || deliver_outbox(session, cache, tx, record));
    true
}

fn person_row(s: &App, p: &Pal, name: &str, person: Option<&str>) -> El {
    let key = person.and_then(person_photo_key);
    row()
        .key(format!("teams-person-{name}"))
        .w_full()
        .h(36.0)
        .px(10.0)
        .gap(10.0)
        .center_y()
        .child(avatar(s, p, key.as_deref(), name, 28.0))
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
            .role("tab").label(label).w(0.0).radius(6.0)
            .fill(if active { p.bg_base } else { p.layer1 }).hover(if active { p.bg_base } else { p.hover })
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
        let query_state = &s.kernel.slots.get(&TEAMS).search_query;
        let query_text = query_state.text.trim().to_string();
        let needle = query_text.to_ascii_lowercase();
        let k = &opencode_ui::palette::kit(p);
        let mut search = rune_kit::TextInput::new(query_state)
            .placeholder("Search chats, people, messages")
            .label("Search")
            .spellcheck(false)
            .width(None)
            .height(28.0)
            .plain();
        if !query_state.text.is_empty() {
            search = search.clear_button().on_action(|s: &mut App, tx: &mut Tx| {
                let slot = s.kernel.slots.get_mut(&TEAMS);
                slot.search_query.replace_text("");
                slot.search_query.focused = true;
                slot.highlighted_message = None;
                slot.reaction_version = slot.reaction_version.wrapping_add(1);
                tx.instant();
            });
        }
        let search_el = search
            .on_edit(|s: &mut App| &mut s.kernel.slots.get_mut(&TEAMS).search_query)
            .build(k)
            .key("teams-search-input")
            .radius(6.0)
            .fill(p.layer1);
        content.push(
            row()
                .w_full()
                .px(10.0)
                .pt(10.0)
                .pb(4.0)
                .gap(6.0)
                .center_y()
                .child(search_el.grow(1.0).shrink())
                .children((!query_text.is_empty()).then(|| {
                    row()
                        .key("teams-search-clear")
                        .role("button")
                        .label("Clear search")
                        .px(6.0)
                        .py(4.0)
                        .radius(4.0)
                        .hover(p.hover)
                        .on_press(|s: &mut App, tx: &mut Tx| {
                            let slot = s.kernel.slots.get_mut(&TEAMS);
                            slot.search_query.replace_text("");
                            slot.highlighted_message = None;
                            slot.reaction_version = slot.reaction_version.wrapping_add(1);
                            tx.instant();
                        })
                        .child(text("Clear").font(CAPTION).color(p.muted))
                })),
        );

        let matching_chats: Vec<(String, String)> = s
            .sessions
            .iter()
            .filter(|info| needle.is_empty() || info.title.to_ascii_lowercase().contains(&needle))
            .take(14)
            .map(|info| (info.id.to_string(), info.title.to_string()))
            .collect();
        content.push(
            text(format!("Chats ({})", matching_chats.len()))
                .font(CAPTION)
                .color(p.faint)
                .px(10.0)
                .pt(8.0)
                .pb(2.0),
        );
        if matching_chats.is_empty() {
            content.push(line_row(p, "teams-search-chats-empty", "No matching chats"));
        } else {
            for (sid, title) in matching_chats {
                let target = sid.clone();
                content.push(
                    row()
                        .key(format!("teams-search-chat-{sid}"))
                        .role("button")
                        .label(format!("Open chat {title}"))
                        .w_full()
                        .min_h(32.0)
                        .px(10.0)
                        .py(6.0)
                        .radius(4.0)
                        .hover(p.hover)
                        .center_y()
                        .on_press(move |s: &mut App, tx: &mut Tx| {
                            s.open_mentioned(&target, tx);
                        })
                        .child(text(title).font(BODY).color(p.text).grow(1.0).shrink().truncate()),
                );
            }
        }

        let matching_people: Vec<String> = ext["people"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str().map(str::to_string))
            .filter(|name| needle.is_empty() || name.to_ascii_lowercase().contains(&needle))
            .collect();
        content.push(
            text(format!("People ({})", matching_people.len()))
                .font(CAPTION)
                .color(p.faint)
                .px(10.0)
                .pt(8.0)
                .pb(2.0),
        );
        if matching_people.is_empty() {
            content.push(line_row(p, "teams-search-people-empty", "No matching people"));
        } else {
            for (idx, name) in matching_people.iter().enumerate() {
                content.push(line_row(p, &format!("teams-search-person-{idx}"), name));
            }
        }

        let matching_msgs: Vec<(String, String)> = ext["messages"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|m| {
                let mid = m["id"].as_str()?.to_string();
                let clean = m["text"].as_str().unwrap_or("").trim().to_string();
                if clean.is_empty() {
                    return None;
                }
                if !needle.is_empty() && !clean.to_ascii_lowercase().contains(&needle) {
                    return None;
                }
                Some((mid, clean))
            })
            .take(12)
            .collect();
        content.push(
            text(format!("Messages ({})", matching_msgs.len()))
                .font(CAPTION)
                .color(p.faint)
                .px(10.0)
                .pt(8.0)
                .pb(2.0),
        );
        if matching_msgs.is_empty() {
            content.push(line_row(p, "teams-search-messages-empty", "No matching messages"));
        } else {
            for (mid, snippet) in matching_msgs {
                let target_mid = mid.clone();
                content.push(
                    row()
                        .key(format!("teams-search-msg-{mid}"))
                        .role("button")
                        .label(format!("Jump to message {snippet}"))
                        .w_full()
                        .min_h(32.0)
                        .px(10.0)
                        .py(6.0)
                        .radius(4.0)
                        .hover(p.hover)
                        .center_y()
                        .on_press(move |s: &mut App, tx: &mut Tx| {
                            let slot = s.kernel.slots.get_mut(&TEAMS);
                            slot.highlighted_message = Some(target_mid.clone());
                            slot.reaction_version = slot.reaction_version.wrapping_add(1);
                            tx.instant();
                        })
                        .child(text(snippet).font(BODY).color(p.text).grow(1.0).shrink().truncate()),
                );
            }
        }
    } else if tab == "shared" {
        let from_slot = s
            .kernel
            .slots
            .untracked(&TEAMS)
            .shared_lines
            .get(session_id)
            .cloned();
        let shared_rows: Vec<(String, String, String, Option<String>)> = ext["shared"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|item| {
                let title = item["title"].as_str().unwrap_or("").trim().to_string();
                if title.is_empty() {
                    return None;
                }
                let badge = item["ext"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| item["kind"].as_str().unwrap_or("FILE").to_ascii_uppercase());
                let by = item["by"].as_str().unwrap_or("");
                let host = item["host"].as_str().unwrap_or("");
                let sub = match (by.is_empty(), host.is_empty()) {
                    (false, false) => format!("{by} · {host}"),
                    (false, true) => by.to_string(),
                    (true, false) => host.to_string(),
                    (true, true) => String::new(),
                };
                let mid = item["messageId"].as_str().filter(|s| !s.is_empty()).map(str::to_string);
                Some((badge, title, sub, mid))
            })
            .collect();
        content.push(
            text(format!("Shared in this chat ({})", shared_rows.len()))
                .font(CAPTION)
                .color(p.faint)
                .px(10.0)
                .pt(10.0)
                .pb(2.0),
        );
        if !shared_rows.is_empty() {
            for (idx, (badge, title, sub, mid)) in shared_rows.into_iter().enumerate() {
                let target_mid = mid.clone();
                let mut item_row = row()
                    .key(format!("teams-shared-{idx}"))
                    .role("button")
                    .label(format!("Jump to shared {title}"))
                    .w_full()
                    .min_h(36.0)
                    .px(10.0)
                    .py(6.0)
                    .gap(8.0)
                    .radius(4.0)
                    .hover(p.hover)
                    .center_y()
                    .child(
                        row()
                            .px(6.0)
                            .py(2.0)
                            .radius(4.0)
                            .fill(p.info.alpha(0.16))
                            .child(text(badge).font(CAPTION).color(p.info)),
                    )
                    .child(
                        col()
                            .grow(1.0)
                            .shrink()
                            .gap(2.0)
                            .child(text(title).font(BODY).color(p.text).truncate())
                            .children((!sub.is_empty()).then(|| text(sub).font(CAPTION).color(p.muted).truncate())),
                    );
                if let Some(m) = target_mid {
                    item_row = item_row.on_press(move |s: &mut App, tx: &mut Tx| {
                        let slot = s.kernel.slots.get_mut(&TEAMS);
                        slot.highlighted_message = Some(m.clone());
                        slot.reaction_version = slot.reaction_version.wrapping_add(1);
                        tx.instant();
                    });
                }
                content.push(item_row);
            }
        } else if let Some(lines) = from_slot.filter(|l| !l.is_empty()) {
            for (idx, line) in lines.iter().enumerate() {
                content.push(line_row(p, &format!("teams-shared-{idx}"), line));
            }
        } else {
            content.push(line_row(p, "teams-shared-empty", "No shared items yet"));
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
            content.push(line_row(p, "teams-no-members", "No members listed"));
        }
        for name in &people {
            content.push(person_row(s, p, name, ext["peopleIds"][name.as_str()].as_str()));
        }
    }
    col()
        .key("teams-inspector")
        .w_full()
        .h_full()
        .radius(10.0).clip_soft(0.0)
        .child(
            row()
                .key("teams-inspector-tabs")
                .w_full()
                .h(48.0)
                .pl(6.0)
                .pr(48.0)
                .center_y()
                .child(row().role("tablist").w_full().gap(2.0).px(3.0).py(3.0).radius(9.0).fill(p.layer1)
                .child(tab_button("people", "People", "people"))
                .child(tab_button("search", "Search", "search"))
                .child(tab_button("shared", "Shared", "shared"))),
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

pub fn emoji_page(s: &App, filter: &str) -> usize {
    let (page_filter, page) = &s.kernel.slots.untracked(&TEAMS).emoji_page;
    if page_filter == filter { *page } else { 0 }
}

pub fn emoji_turn_page(s: &mut App, filter: &str, pages: usize) {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let page = if slot.emoji_page.0 == filter { slot.emoji_page.1 } else { 0 };
    slot.emoji_page = (filter.to_string(), (page + 1) % pages.max(1));
}

pub fn recent_emoji(s: &App) -> &[teams_core::recent_emoji::Entry] {
    &s.kernel.slots.untracked(&TEAMS).recent_emoji
}

pub fn touch_recent_emoji(s: &mut App, key: &str) {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    teams_core::recent_emoji::touch(&mut slot.recent_emoji, key);
    if let Some(cache) = slot.cache.clone() {
        let _ = teams_core::recent_emoji::save(&cache, &slot.recent_emoji);
    }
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
