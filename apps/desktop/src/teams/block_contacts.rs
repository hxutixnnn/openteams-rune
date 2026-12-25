use std::collections::HashMap;

use rune::Tx;
use teams_core::cache::Cache;

use super::TEAMS;
use crate::App;

const FILE: &str = "teams_blocked_contacts.json";

#[derive(Default)]
pub(super) struct State {
    contacts: HashMap<String, String>,
}

pub(super) fn from_cache(cache: Option<&Cache>) -> State {
    State { contacts: cache.and_then(|cache| cache.load_json::<HashMap<String, String>>(FILE)).unwrap_or_default() }
}

pub(super) fn reset(s: &mut App) {
    let cache = s.kernel.slots.get(&TEAMS).cache.clone();
    s.kernel.slots.get_mut(&TEAMS).blocked_contacts = from_cache(cache.as_ref());
}

fn key(person_id: &str) -> String {
    teams_core::client::oid_of(person_id).unwrap_or_else(|| person_id.trim().to_ascii_lowercase())
}

pub(crate) fn is_blocked(s: &App, person_id: &str) -> bool {
    let key = key(person_id);
    !key.is_empty() && s.kernel.slots.get(&TEAMS).blocked_contacts.contacts.contains_key(&key)
}

pub(crate) fn list(s: &App) -> Vec<(String, String)> {
    let slot = s.kernel.slots.get(&TEAMS);
    let mut items: Vec<(String, String)> = slot.blocked_contacts.contacts.iter().map(|(id, name)| (id.clone(), name.clone())).collect();
    items.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()).then(a.0.cmp(&b.0)));
    items
}

fn save(slot: &mut super::TeamsSlot) {
    if let Some(cache) = &slot.cache {
        let _ = cache.save_json(FILE, &slot.blocked_contacts.contacts);
    }
}

fn bump(slot: &mut super::TeamsSlot) {
    slot.reaction_version = slot.reaction_version.wrapping_add(1);
    slot.unread_version = slot.unread_version.wrapping_add(1);
}

pub(crate) fn toggle(s: &mut App, tx: &mut Tx, person_id: &str, name: &str) {
    let key = key(person_id);
    if key.is_empty() { return; }
    let slot = s.kernel.slots.get_mut(&TEAMS);
    if slot.blocked_contacts.contacts.remove(&key).is_none() {
        slot.blocked_contacts.contacts.insert(key, name.to_string());
    }
    save(slot);
    bump(slot);
    tx.instant();
}

pub(crate) fn unblock(s: &mut App, tx: &mut Tx, person_id: &str) {
    let key = key(person_id);
    let slot = s.kernel.slots.get_mut(&TEAMS);
    if slot.blocked_contacts.contacts.remove(&key).is_some() {
        save(slot);
        bump(slot);
    }
    tx.instant();
}
