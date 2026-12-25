use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

use opencode_kit::model::Attachment;
use rune::{El, SurfaceFit, Tx, el, text};
use teams_core::client::custom_emoji::{self, CustomEmoji};

use super::lanes::synthetic_teams_dir;
use super::{CAPTION, TEAMS};
use crate::App;
use crate::palette::Pal;

#[derive(Default)]
pub(super) struct State {
    loaded: bool,
    loading: bool,
    items: Vec<CustomEmoji>,
    task: Option<Receiver<Result<Vec<CustomEmoji>, String>>>,
    error: Option<String>,
}

pub(crate) fn thumb_url(name: &str) -> String {
    format!("https://statics.teams.cdn.office.net/openteams/custom-emoji/{name}.png")
}

pub(super) fn reset(s: &mut App) {
    s.kernel.slots.get_mut(&TEAMS).custom_emoji = State::default();
}

pub(crate) fn lookup(s: &App, key: &str) -> Option<CustomEmoji> {
    let state = &s.kernel.slots.get(&TEAMS).custom_emoji;
    state.items.iter().find(|item| item.display_name == key || item.id == key).cloned()
}

pub(crate) fn matches(s: &App, filter: &str) -> Vec<CustomEmoji> {
    let state = &s.kernel.slots.get(&TEAMS).custom_emoji;
    state.items.iter().filter(|item| {
        filter.is_empty() || item.display_name.to_ascii_lowercase().contains(&filter.to_ascii_lowercase())
    }).take(8).cloned().collect()
}

pub(crate) fn error(s: &App) -> Option<String> {
    s.kernel.slots.get(&TEAMS).custom_emoji.error.clone()
}

pub(crate) fn face(s: &App, p: &Pal, key: &str, size: f32) -> Option<El> {
    let item = lookup(s, key)?;
    let url = thumb_url(&item.display_name);
    match s.composer_ext.attach.store.markdown.read_image(None, &url) {
        Ok(Some(img)) if img.is_ready() && img.error().is_none() => Some(
            el().key(format!("teams-custom-emoji-face-{}", item.display_name))
                .size(size, size).pixels_fit(img.pixels(), SurfaceFit::Fit),
        ),
        _ => Some(text(format!(":{}:", item.display_name)).font(CAPTION).color(p.muted).w(size).truncate()),
    }
}

fn remember(s: &mut App, key: &str) {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    teams_core::recent_emoji::record_use(&mut slot.recent_emoji, key);
    if let Some(cache) = &slot.cache {
        let _ = teams_core::recent_emoji::save(cache, &slot.recent_emoji);
    }
}

pub(crate) fn send_as_image(s: &mut App, name: &str) -> bool {
    let Some(item) = lookup(s, name) else { return false };
    let Some(bytes) = s.kernel.slots.get(&TEAMS).cache.as_ref().and_then(|cache| cache.load_image(&thumb_url(name))) else { return false };
    let extension = if item.content_type == "image/gif" { "gif" } else { "png" };
    remember(s, name);
    super::uploads::attach(s, Attachment {
        name: format!("{name}.{extension}"),
        mime: item.content_type,
        bytes: bytes.into(),
        media: None,
    });
    true
}

pub(crate) fn set_reaction(s: &App, message_id: &str, key: &str, add: bool) {
    let Some(emoji) = lookup(s, key) else { return };
    let active_sid = match &*s.route {
        crate::Route::Session { id, .. } => id.clone(),
        _ => return,
    };
    let (session, chat) = {
        let slot = s.kernel.slots.get(&TEAMS);
        (slot.session.clone(), slot.chat_by_session.get(&active_sid).cloned())
    };
    let (Some(session), Some(chat)) = (session, chat) else { return };
    let message_id = message_id.to_string();
    let dir = synthetic_teams_dir();
    std::thread::spawn(move || {
        let _ = custom_emoji::set_reaction(&session, &chat, &message_id, &emoji, add, dir.as_deref());
    });
}

pub(super) fn poll(s: &mut App, tx: &mut Tx) -> bool {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let Some(session) = slot.session.clone() else { return false };
    let state = &mut slot.custom_emoji;
    if let Some(rx) = &state.task {
        match rx.try_recv() {
            Err(TryRecvError::Empty) => {
                tx.wake_after(Duration::from_millis(40));
                return false;
            }
            result => {
                state.task = None;
                state.loading = false;
                state.loaded = true;
                match result.unwrap_or_else(|_| Err("Custom emoji lookup interrupted.".into())) {
                    Ok(items) => {
                        state.items = items;
                        state.error = None;
                    }
                    Err(error) => state.error = Some(error),
                }
                return true;
            }
        }
    }
    if state.loaded || state.loading {
        return false;
    }
    let cache = slot.cache.clone();
    let dir = synthetic_teams_dir();
    let (send, rx) = channel();
    state.task = Some(rx);
    state.loading = true;
    state.error = None;
    std::thread::spawn(move || {
        let result = custom_emoji::list(&session, dir.as_deref()).and_then(|items| {
            for item in &items {
                let bytes = custom_emoji::fetch_value(&session, &item.display_name, dir.as_deref())?;
                if let Some(cache) = &cache {
                    cache.save_image(&thumb_url(&item.display_name), &bytes).map_err(|error| error.to_string())?;
                }
            }
            Ok(items)
        });
        let _ = send.send(result);
    });
    tx.wake_after(Duration::from_millis(40));
    true
}
