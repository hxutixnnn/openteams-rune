use serde::{Deserialize, Serialize};

use crate::cache::Cache;

pub const FILE: &str = "emoji_recent.json";
pub const LIMIT: usize = 24;
pub const DEFAULTS: [&str; 6] = ["like", "heart", "laugh", "surprised", "sad", "angry"];

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Entry {
    pub key: String,
    pub uses: u32,
}

pub fn load(cache: &Cache) -> Vec<Entry> {
    let mut entries: Vec<Entry> = cache.load_json(FILE).unwrap_or_default();
    entries.truncate(LIMIT);
    entries
}

pub fn save(cache: &Cache, entries: &[Entry]) -> Result<(), String> {
    cache.save_json(FILE, &entries)
}

pub fn record_use(entries: &mut Vec<Entry>, key: &str) {
    promote(entries, key, 1);
}

pub fn touch(entries: &mut Vec<Entry>, key: &str) {
    promote(entries, key, 0);
}

pub fn most_used(entries: &[Entry], count: usize) -> Vec<String> {
    let mut ranked: Vec<&Entry> = entries.iter().collect();
    ranked.sort_by_key(|entry| std::cmp::Reverse(entry.uses));
    ranked
        .into_iter()
        .take(count)
        .map(|entry| entry.key.clone())
        .collect()
}

pub fn quick_reactions(entries: &[Entry]) -> Vec<String> {
    let used: Vec<Entry> = entries
        .iter()
        .filter(|entry| entry.uses > 0)
        .cloned()
        .collect();
    let mut chosen = most_used(&used, DEFAULTS.len());
    for key in DEFAULTS {
        if chosen.len() == DEFAULTS.len() {
            break;
        }
        if !chosen.iter().any(|present| same_emoji(present, key)) {
            chosen.push(key.to_owned());
        }
    }
    chosen
}

pub fn rank(
    entries: &[Entry],
    hits: Vec<(&'static str, &'static str)>,
) -> Vec<(&'static str, &'static str)> {
    let mut ordered: Vec<(usize, (&'static str, &'static str))> = hits
        .into_iter()
        .map(|hit| (position_of(entries, hit.0).unwrap_or(usize::MAX), hit))
        .collect();
    ordered.sort_by_key(|&(position, _)| position);
    ordered.into_iter().map(|(_, hit)| hit).collect()
}

fn promote(entries: &mut Vec<Entry>, key: &str, uses: u32) {
    let identity = identity_of(key);
    let previous = entries
        .iter()
        .position(|entry| identity_of(&entry.key) == identity)
        .map(|position| entries.remove(position).uses);
    entries.insert(
        0,
        Entry {
            key: key.to_owned(),
            uses: previous.unwrap_or(0) + uses,
        },
    );
    entries.truncate(LIMIT);
}

fn position_of(entries: &[Entry], key: &str) -> Option<usize> {
    let identity = identity_of(key);
    entries
        .iter()
        .position(|entry| identity_of(&entry.key) == identity)
}

fn same_emoji(left: &str, right: &str) -> bool {
    identity_of(left) == identity_of(right)
}

fn identity_of(key: &str) -> String {
    let glyph = crate::emoji::glyph_of(key).unwrap_or(key);
    glyph.strip_suffix('\u{fe0f}').unwrap_or(glyph).to_owned()
}
