use std::collections::HashMap;

use rune::Tx;
use teams_core::cache::Cache;

use super::lanes::synthetic_teams_dir;
use super::TEAMS;
use crate::App;

const WATCH_FILE: &str = "teams_watch.json";

#[derive(Default)]
pub(super) struct State {
    watched: HashMap<String, String>,
    pending: Vec<(String, String)>,
}

pub(super) fn load(cache: &Cache) -> HashMap<String, String> {
    cache.load_json::<HashMap<String, String>>(WATCH_FILE).unwrap_or_default()
}

pub(super) fn from_cache(cache: Option<&Cache>) -> State {
    State {
        watched: cache.map(load).unwrap_or_default(),
        pending: Vec::new(),
    }
}

pub(super) fn reset(s: &mut App) {
    let cache = s.kernel.slots.get(&TEAMS).cache.clone();
    s.kernel.slots.get_mut(&TEAMS).watch = from_cache(cache.as_ref());
}

pub fn is_watched(s: &App, person_id: &str) -> bool {
    s.kernel.slots.get(&TEAMS).watch.watched.contains_key(person_id)
}

fn save(slot: &mut super::TeamsSlot) {
    if let Some(cache) = &slot.cache {
        let _ = cache.save_json(WATCH_FILE, &slot.watch.watched);
    }
}

pub fn toggle(s: &mut App, tx: &mut Tx, person_id: &str, name: &str) {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    if slot.watch.watched.remove(person_id).is_none() {
        slot.watch.watched.insert(person_id.to_string(), name.to_string());
    }
    save(slot);
    tx.instant();
}

pub(super) fn presence_available(state: &mut State, person_id: &str, availability: &str) {
    if !availability.eq_ignore_ascii_case("available") && !availability.eq_ignore_ascii_case("online") {
        return;
    }
    if let Some(name) = state.watched.get(person_id) {
        state.pending.push((person_id.to_string(), name.clone()));
    }
}

pub(super) fn poll(s: &mut App, _tx: &mut Tx) -> bool {
    let watched = {
        let slot = s.kernel.slots.get_mut(&TEAMS);
        if slot.watch.pending.is_empty() {
            return false;
        }
        std::mem::take(&mut slot.watch.pending)
    };
    let mut changed = false;
    for (person_id, name) in watched {
        let still = {
            let slot = s.kernel.slots.get_mut(&TEAMS);
            let removed = slot.watch.watched.remove(&person_id);
            if removed.is_some() {
                save(slot);
            }
            removed.is_some()
        };
        if !still {
            continue;
        }
        changed = true;
        let title = "Teams · Available";
        let body = format!("{name} is available");
        if synthetic_teams_dir().is_some() {
            if let Some(path) = std::env::var_os("OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND") {
                teams_core::client::record_notification(&path, &person_id, &person_id, title, &body, s.settings.teams_notify_sound);
            }
        } else if !crate::windows::app_focused(s) {
            teams_core::notify::post(title, &body, &person_id, &person_id, s.settings.teams_notify_sound);
        }
        crate::status_toast::say(s, "Available", &format!("{name} is available"));
    }
    changed
}
