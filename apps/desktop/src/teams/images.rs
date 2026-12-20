use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use rune::TextStyle;
use rune::{El, el, text};

use teams_core::client::SkypeCred;
use teams_core::domain::{Chat, Person, Session};

use crate::App;
use crate::palette::Pal;

use super::{ImageFetchState, TEAMS, TeamsUpdate, enabled};

static FIXTURE_PNG: &[u8] = include_bytes!("../../assets/teams-inline.png");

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
        if path == "preview.jpg"
            && let Some((scope, src)) = directory.strip_prefix(PREVIEW_DIR).and_then(|dir| dir.split_once(':'))
        {
            let (session, cache) = {
                let guard = state.lock().unwrap_or_else(|e| e.into_inner());
                (guard.session.clone(), guard.cache.clone())
            };
            if scope != photo_scope(session.as_ref()) { return Err("Account changed".into()); }
            let session = session.ok_or("Signed out")?;
            if let Some(bytes) = cache.as_ref().and_then(|cache| cache.load_image(directory)).filter(|b| image_magic_ok(b)) {
                return Ok(bytes);
            }
            let synthetic = super::lanes::synthetic_teams_dir();
            if crate::headless() && synthetic.is_none() { return Err("No preview fixture".into()); }
            let bytes = teams_core::client::preview::thumbnail(&session, src, synthetic.as_deref())
                .filter(|b| image_magic_ok(b)).ok_or("No preview image")?;
            if let Some(cache) = cache { let _ = cache.save_image(directory, &bytes); }
            return Ok(bytes);
        }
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

pub(crate) fn sync_image_state(s: &mut App) {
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

pub(super) const PHOTO_DIR: &str = "\0teams-photo:";
pub(super) const PREVIEW_DIR: &str = "\0teams-preview:";

const AVATAR: TextStyle = TextStyle::new(9.0, 530.0).lh(16.0);

fn initials(name: &str) -> String {
    name.split_whitespace().filter_map(|part| part.chars().next()).take(2).flat_map(char::to_uppercase).collect()
}

pub(crate) fn person_photo_key(person_id: &str) -> Option<String> {
    teams_core::client::oid_of(person_id).map(|oid| format!("photo:{oid}"))
}

fn is_self_person(own_id: &str, own_name: &str, person: &Person) -> bool {
    let own_oid = teams_core::client::oid_of(own_id);
    if let Some(own) = own_oid {
        return teams_core::client::oid_of(&person.id).as_deref() == Some(own.as_str());
    }
    (!own_id.is_empty() && (person.id == own_id || person.id.ends_with(own_id))) || (!own_name.is_empty() && person.name == own_name)
}

pub(crate) fn chat_avatar_key(chat: &Chat, own_id: &str, own_name: &str) -> Option<String> {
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

pub(crate) fn photo_scope(session: Option<&Session>) -> String {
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

pub(crate) fn start_avatar_pump(s: &mut App) {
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

pub(crate) fn avatar(s: &App, p: &Pal, key: Option<&str>, name: &str, size: f32) -> El {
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
