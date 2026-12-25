use std::collections::HashMap;

use rune::Tx;
use teams_core::cache::Cache;

use super::TEAMS;
use crate::App;

const FILE: &str = "teams_priority_contacts.json";

#[derive(Default)]
pub(super) struct State {
    contacts: HashMap<String, String>,
}

pub(super) fn from_cache(cache: Option<&Cache>) -> State {
    State { contacts: cache.and_then(|cache| cache.load_json::<HashMap<String, String>>(FILE)).unwrap_or_default() }
}

pub(super) fn reset(s: &mut App) {
    let cache = s.kernel.slots.get(&TEAMS).cache.clone();
    s.kernel.slots.get_mut(&TEAMS).priority = from_cache(cache.as_ref());
}

fn key(person_id: &str) -> String {
    teams_core::client::oid_of(person_id).unwrap_or_else(|| person_id.trim().to_ascii_lowercase())
}

pub(crate) fn is_priority(s: &App, person_id: &str) -> bool {
    s.kernel.slots.get(&TEAMS).priority.contacts.contains_key(&key(person_id))
}

fn save(slot: &mut super::TeamsSlot) {
    if let Some(cache) = &slot.cache {
        let _ = cache.save_json(FILE, &slot.priority.contacts);
    }
}

pub(crate) fn toggle(s: &mut App, tx: &mut Tx, person_id: &str, name: &str) {
    let key = key(person_id);
    if key.is_empty() { return; }
    let slot = s.kernel.slots.get_mut(&TEAMS);
    if slot.priority.contacts.remove(&key).is_none() {
        slot.priority.contacts.insert(key, name.to_string());
    }
    save(slot);
    tx.instant();
}
