use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, MutexGuard};

use serde::{Deserialize, Serialize};

use crate::cache::Cache;
use crate::client::now_epoch_secs;

const GROUP_KEY_PREFIX: &str = "groupphoto:";

pub const INDEX_FILE: &str = "avatars.json";
pub const MAX_AGE_SECS: i64 = 7 * 24 * 60 * 60;
pub const RETRY_COOLDOWN_SECS: i64 = 60 * 60;
pub const BATCH: usize = 60;
pub const GROUP_CONCURRENCY: usize = 4;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AvatarEntry {
    pub fetched_at: i64,
    pub failed: bool,
}

pub type AvatarIndex = HashMap<String, AvatarEntry>;

#[derive(Default)]
pub struct Claims {
    in_flight: Mutex<HashSet<String>>,
}

impl Claims {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn claim(&self, key: &str) -> bool {
        self.locked().insert(key.to_string())
    }

    pub fn release(&self, key: &str) {
        self.locked().remove(key);
    }

    pub fn is_claimed(&self, key: &str) -> bool {
        self.locked().contains(key)
    }

    fn locked(&self) -> MutexGuard<'_, HashSet<String>> {
        self.in_flight
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

pub fn now_secs() -> i64 {
    now_epoch_secs() as i64
}

pub fn load_index(cache: &Cache) -> AvatarIndex {
    cache.load_json(INDEX_FILE).unwrap_or_default()
}

pub fn save_index(cache: &Cache, index: &AvatarIndex) -> Result<(), String> {
    cache.save_json(INDEX_FILE, index)
}

pub fn is_fresh(index: &AvatarIndex, key: &str, now: i64) -> bool {
    index
        .get(key)
        .is_some_and(|entry| !entry.failed && now.saturating_sub(entry.fetched_at) < MAX_AGE_SECS)
}

pub fn needs_fetch(index: &AvatarIndex, key: &str, now: i64) -> bool {
    match index.get(key) {
        Some(entry) if entry.failed => now.saturating_sub(entry.fetched_at) >= MAX_AGE_SECS,
        _ => !is_fresh(index, key, now),
    }
}

pub fn plan(index: &AvatarIndex, keys: &[String], now: i64, claims: &Claims) -> Vec<String> {
    let mut wanted = keys.to_vec();
    wanted.sort();
    wanted.dedup();
    wanted
        .into_iter()
        .filter(|key| needs_fetch(index, key, now))
        .filter(|key| claims.claim(key))
        .collect()
}

pub fn chunks(keys: Vec<String>) -> Vec<Vec<String>> {
    keys.chunks(BATCH).map(|chunk| chunk.to_vec()).collect()
}

pub fn is_group_key(key: &str) -> bool {
    key.starts_with(GROUP_KEY_PREFIX)
}

pub fn record_success(index: &mut AvatarIndex, key: &str, now: i64) {
    index.insert(
        key.to_string(),
        AvatarEntry {
            fetched_at: now,
            failed: false,
        },
    );
}

pub fn record_failure(index: &mut AvatarIndex, key: &str, now: i64) {
    index.insert(
        key.to_string(),
        AvatarEntry {
            fetched_at: now - MAX_AGE_SECS + RETRY_COOLDOWN_SECS,
            failed: true,
        },
    );
}

pub fn forget(cache: &Cache, key: &str) {
    let mut index = load_index(cache);
    if index.remove(key).is_some() {
        let _ = save_index(cache, &index);
    }
    cache.remove_image(key);
}
