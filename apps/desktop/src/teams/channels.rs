use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use opencode_kernel::AppOverlays;
use opencode_ui::widgets;
use rune::{Cx, El, TextEdit, Tx, col, row, text};
use rune_kit::TextInput;
use serde::{Deserialize, Serialize};

use teams_core::client::channels::{self as core, ChannelFile, ChannelPost};
use teams_core::domain::{ChannelRef, TeamSection};

use super::lanes::synthetic_teams_dir;
use super::{BODY, BODY_MED, CAPTION, TEAMS};
use crate::App;
use crate::palette::Pal;
use crate::popup::{self, Item, Menu};

pub const CHANNEL_OVERLAY_ID: &str = "dialog.teams_channel";
const CHANNELS_CACHE: &str = "teams_channels.json";
const FOLLOW_CACHE: &str = "teams_channel_follows.json";

#[derive(Clone, Default, Serialize, Deserialize)]
struct FollowState {
    channels: HashMap<String, Vec<String>>,
    threads: HashMap<String, Vec<String>>,
    muted: HashSet<String>,
}

impl FollowState {
    fn empty(&self) -> bool {
        self.channels.is_empty() && self.threads.is_empty()
    }
}

#[derive(Clone)]
enum EditKind {
    Team,
    Channel { team_id: String },
    Rename { team_id: String, channel_id: String },
}

struct Edit {
    kind: EditKind,
    name: TextEdit,
}

enum Done {
    Post(ChannelPost),
    Reply(String, ChannelPost),
    Team(TeamSection),
    Channel(String, ChannelRef),
    Rename(String, String, ChannelRef),
    Delete(String, String),
}

#[derive(Default)]
pub(super) struct State {
    teams: Vec<TeamSection>,
    pub(super) loaded: bool,
    pub expanded: bool,
    load_task: Option<Receiver<Result<Vec<TeamSection>, String>>>,
    error: Option<String>,
    open: bool,
    team_id: Option<String>,
    channel_id: Option<String>,
    channel_name: String,
    tab: String,
    posts: Vec<ChannelPost>,
    posts_loading: bool,
    posts_error: Option<String>,
    posts_task: Option<Receiver<Result<Vec<ChannelPost>, String>>>,
    write_task: Option<Receiver<Result<Done, String>>>,
    files: Vec<ChannelFile>,
    files_loaded: bool,
    files_task: Option<Receiver<Result<Vec<ChannelFile>, String>>>,
    compose: TextEdit,
    reply_to: Option<String>,
    edit: Option<Edit>,
    follow: FollowState,
    follow_loaded: bool,
    poll_task: Option<Receiver<Result<Vec<(String, Vec<ChannelPost>)>, String>>>,
    refresh_due: Option<Instant>,
}

pub(super) fn reset(s: &mut App) {
    let state = &mut s.kernel.slots.get_mut(&TEAMS).channels;
    let was_open = std::mem::take(&mut state.open);
    *state = State::default();
    if was_open {
        s.on_overlay_closed(CHANNEL_OVERLAY_ID);
    }
}

pub fn close_channel(s: &mut App, tx: &mut Tx) {
    s.kernel.slots.get_mut(&TEAMS).channels.open = false;
    s.on_overlay_closed(CHANNEL_OVERLAY_ID);
    tx.instant();
}

fn save_teams(slot: &mut super::TeamsSlot) {
    if let Some(cache) = &slot.cache {
        let _ = cache.save_json(CHANNELS_CACHE, &slot.channels.teams);
    }
}

fn save_follow(slot: &mut super::TeamsSlot) {
    if let Some(cache) = &slot.cache {
        let _ = cache.save_json(FOLLOW_CACHE, &slot.channels.follow);
    }
}

fn start_load(slot: &mut super::TeamsSlot, tx: &mut Tx) {
    let Some(session) = slot.session.clone() else { return };
    let dir = synthetic_teams_dir();
    let (send, recv) = channel();
    slot.channels.load_task = Some(recv);
    slot.channels.error = None;
    std::thread::spawn(move || {
        let _ = send.send(core::teams_channels(&session, dir.as_deref()));
    });
    tx.wake_after(Duration::from_millis(40));
}

fn start_posts(s: &mut App, tx: &mut Tx, team_id: String, channel_id: String) {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let Some(session) = slot.session.clone() else { return };
    let dir = synthetic_teams_dir();
    let (send, recv) = channel();
    slot.channels.posts_task = Some(recv);
    slot.channels.posts_loading = true;
    slot.channels.posts_error = None;
    std::thread::spawn(move || {
        let _ = send.send(core::channel_posts(&session, &team_id, &channel_id, dir.as_deref()));
    });
    tx.wake_after(Duration::from_millis(40));
}

fn start_files(s: &mut App, tx: &mut Tx, team_id: String, channel_id: String) {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let Some(session) = slot.session.clone() else { return };
    let dir = synthetic_teams_dir();
    let (send, recv) = channel();
    slot.channels.files_task = Some(recv);
    slot.channels.files_loaded = false;
    std::thread::spawn(move || {
        let _ = send.send(core::channel_files(&session, &team_id, &channel_id, dir.as_deref()));
    });
    tx.wake_after(Duration::from_millis(40));
}

pub(crate) fn open_channel(s: &mut App, tx: &mut Tx, team_id: &str, channel_id: &str, name: &str) {
    let state = &mut s.kernel.slots.get_mut(&TEAMS).channels;
    state.open = true;
    state.team_id = Some(team_id.to_string());
    state.channel_id = Some(channel_id.to_string());
    state.channel_name = name.to_string();
    state.tab = "posts".to_string();
    state.posts.clear();
    state.posts_error = None;
    state.reply_to = None;
    state.compose = TextEdit::new("");
    state.files.clear();
    state.files_loaded = false;
    s.on_overlay_opened(CHANNEL_OVERLAY_ID, tx.focused().map(str::to_owned));
    start_posts(s, tx, team_id.to_string(), channel_id.to_string());
    tx.instant();
}

pub(crate) fn open_by_id(s: &mut App, tx: &mut Tx, team_id: &str, channel_id: &str) -> bool {
    let found = s.kernel.slots.get(&TEAMS).channels.teams.iter()
        .find(|team| team.id == team_id)
        .and_then(|team| team.channels.iter().find(|channel| channel.id == channel_id))
        .map(|channel| channel.name.clone());
    let Some(name) = found else { return false };
    open_channel(s, tx, team_id, channel_id, &name);
    true
}

pub(crate) fn known(s: &App, team_id: &str, channel_id: &str) -> bool {
    s.kernel.slots.get(&TEAMS).channels.teams.iter()
        .any(|team| team.id == team_id && team.channels.iter().any(|channel| channel.id == channel_id))
}

fn open_editor(s: &mut App, kind: EditKind, initial: &str, anchor: String, tx: &mut Tx) {
    let mut name = TextEdit::default();
    name.replace_text(initial);
    s.kernel.slots.get_mut(&TEAMS).channels.edit = Some(Edit { kind, name });
    let initial = initial.to_string();
    tx.instant();
    popup::open_with_field(
        s,
        "Name",
        &initial,
        |_: &App, _: &Pal| rune::el(),
        |s: &mut App, value: &str, tx: &mut Tx| {
            if let Some(edit) = &mut s.kernel.slots.get_mut(&TEAMS).channels.edit {
                edit.name.replace_text(value);
            }
            tx.instant();
        },
        |_: &mut App, _: &str, _: &mut Tx| {},
        move |_: &App| Menu::new("Name").item(Item::new("save-channel", "Save")),
        anchor,
        tx,
        move |s: &mut App, picked, tx: &mut Tx| {
            if picked == Some("save-channel") {
                submit_edit(s, tx);
            } else {
                s.kernel.slots.get_mut(&TEAMS).channels.edit = None;
            }
        },
    );
}

fn submit_edit(s: &mut App, tx: &mut Tx) {
    let Some(edit) = s.kernel.slots.get_mut(&TEAMS).channels.edit.take() else { return };
    let name = edit.name.text.trim().to_string();
    if name.is_empty() {
        crate::status_toast::fail(s, "Channel name is empty.", "");
        return;
    }
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let Some(session) = slot.session.clone() else { return };
    if slot.channels.write_task.is_some() {
        crate::status_toast::fail(s, "Wait for the previous channel change to finish.", "");
        return;
    }
    let dir = synthetic_teams_dir();
    let (send, recv) = channel();
    slot.channels.write_task = Some(recv);
    std::thread::spawn(move || {
        let result = match edit.kind {
            EditKind::Team => core::create_team(&session, &name, dir.as_deref()).map(Done::Team),
            EditKind::Channel { team_id } => core::create_channel(&session, &team_id, &name, dir.as_deref())
                .map(|channel| Done::Channel(team_id, channel)),
            EditKind::Rename { team_id, channel_id } => core::rename_channel(&session, &team_id, &channel_id, &name, dir.as_deref())
                .map(|channel| Done::Rename(team_id, channel_id, channel)),
        };
        let _ = send.send(result);
    });
    tx.wake_after(Duration::from_millis(40));
    tx.instant();
}

fn open_delete(s: &mut App, tx: &mut Tx) {
    let slot = s.kernel.slots.get(&TEAMS);
    let (Some(team), Some(channel_id)) = (slot.channels.team_id.clone(), slot.channels.channel_id.clone()) else { return };
    let menu = Menu::new("Delete channel").item(Item::new("confirm-delete-channel", "Delete channel"));
    tx.instant();
    popup::open(s, menu, "teams-channel-delete", tx, move |s: &mut App, picked, tx| {
        if picked != Some("confirm-delete-channel") {
            return;
        }
        let slot = s.kernel.slots.get_mut(&TEAMS);
        let Some(session) = slot.session.clone() else { return };
        if slot.channels.write_task.is_some() {
            crate::status_toast::fail(s, "Wait for the previous channel change to finish.", "");
            return;
        }
        let dir = synthetic_teams_dir();
        let (send, recv) = channel();
        slot.channels.write_task = Some(recv);
        let (team_id, channel_id) = (team.clone(), channel_id.clone());
        std::thread::spawn(move || {
            let _ = send.send(core::delete_channel(&session, &team_id, &channel_id, dir.as_deref()).map(|()| Done::Delete(team_id, channel_id)));
        });
        tx.wake_after(Duration::from_millis(40));
        tx.instant();
    });
}

fn send_channel(s: &mut App, tx: &mut Tx) {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let text_value = slot.channels.compose.text.trim().to_string();
    if text_value.is_empty() {
        return;
    }
    let (Some(session), Some(team_id), Some(channel_id)) = (slot.session.clone(), slot.channels.team_id.clone(), slot.channels.channel_id.clone()) else { return };
    if slot.channels.write_task.is_some() {
        crate::status_toast::fail(s, "Wait for the previous channel post to finish.", "");
        return;
    }
    let html: String = text_value.split('\n').map(|line| format!("<p>{}</p>", teams_core::client::escape_html(line))).collect();
    let parent = slot.channels.reply_to.clone();
    let dir = synthetic_teams_dir();
    let (send, recv) = channel();
    slot.channels.write_task = Some(recv);
    slot.channels.compose = TextEdit::new("");
    std::thread::spawn(move || {
        let result = match parent {
            Some(parent) => core::create_reply(&session, &team_id, &channel_id, &parent, &html, dir.as_deref())
                .map(|reply| Done::Reply(parent, reply)),
            None => core::create_post(&session, &team_id, &channel_id, &html, dir.as_deref()).map(Done::Post),
        };
        let _ = send.send(result);
    });
    tx.wake_after(Duration::from_millis(40));
    tx.instant();
}

fn follow_key(channel_id: &str, post_id: &str) -> String {
    format!("{channel_id}::{post_id}")
}

fn toggle_channel_follow(s: &mut App, tx: &mut Tx) {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let Some(channel_id) = slot.channels.channel_id.clone() else { return };
    if slot.channels.follow.channels.contains_key(&channel_id) {
        slot.channels.follow.channels.remove(&channel_id);
    } else {
        let seen: Vec<String> = slot.channels.posts.iter().map(|post| post.id.clone()).collect();
        slot.channels.follow.channels.insert(channel_id, seen);
    }
    save_follow(slot);
    tx.instant();
}

fn toggle_thread_follow(s: &mut App, tx: &mut Tx, post_id: &str) {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let Some(channel_id) = slot.channels.channel_id.clone() else { return };
    let key = follow_key(&channel_id, post_id);
    if slot.channels.follow.threads.contains_key(&key) {
        slot.channels.follow.threads.remove(&key);
    } else {
        let seen = slot.channels.posts.iter().find(|post| post.id == post_id)
            .map(|post| post.replies.iter().map(|reply| reply.id.clone()).collect())
            .unwrap_or_default();
        slot.channels.follow.threads.insert(key, seen);
    }
    save_follow(slot);
    tx.instant();
}

fn toggle_channel_mute(s: &mut App, tx: &mut Tx) {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let Some(channel_id) = slot.channels.channel_id.clone() else { return };
    if !slot.channels.follow.muted.remove(&channel_id) {
        slot.channels.follow.muted.insert(channel_id);
    }
    save_follow(slot);
    tx.instant();
}

fn preview_of(html: &str) -> String {
    teams_core::html::one_line(&teams_core::html::plain_text(html))
}

fn emit_notification(s: &mut App, channel_id: &str, channel_name: &str, post_id: &str, sender: &str, preview: &str) {
    let title = format!("Teams · {channel_name}");
    let body = if s.settings.teams_notify_preview {
        if sender.trim().is_empty() { preview.to_string() } else { format!("{sender}: {preview}") }
    } else {
        "New channel post".to_string()
    };
    let sound = s.settings.teams_notify_sound;
    if synthetic_teams_dir().is_some() {
        if let Some(path) = std::env::var_os("OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND") {
            teams_core::client::record_notification(&path, channel_id, post_id, &title, &body, sound);
        }
    } else if !crate::windows::app_focused(s) {
        teams_core::notify::post(&title, &body, channel_id, post_id, sound);
    }
}

fn channel_poll_interval() -> Duration {
    if synthetic_teams_dir().is_some() {
        if let Some(ms) = std::env::var("OPENTEAMS_RUNE_SYNTHETIC_CHANNEL_POLL_MS").ok().and_then(|v| v.parse::<u64>().ok()) {
            return Duration::from_millis(ms.max(50));
        }
    }
    Duration::from_secs(30)
}

fn start_follow_poll(slot: &mut super::TeamsSlot, tx: &mut Tx) {
    let Some(session) = slot.session.clone() else { return };
    let mut wanted: Vec<(String, String)> = Vec::new();
    for channel_id in slot.channels.follow.channels.keys() {
        for team in &slot.channels.teams {
            if team.channels.iter().any(|channel| &channel.id == channel_id) {
                wanted.push((team.id.clone(), channel_id.clone()));
                break;
            }
        }
    }
    for key in slot.channels.follow.threads.keys() {
        if let Some((channel_id, _)) = key.split_once("::") {
            let channel_id = channel_id.to_string();
            if wanted.iter().any(|(_, id)| id == &channel_id) { continue; }
            for team in &slot.channels.teams {
                if team.channels.iter().any(|channel| channel.id == channel_id) {
                    wanted.push((team.id.clone(), channel_id.clone()));
                    break;
                }
            }
        }
    }
    if wanted.is_empty() { return; }
    let dir = synthetic_teams_dir();
    let (send, recv) = channel();
    slot.channels.poll_task = Some(recv);
    std::thread::spawn(move || {
        let mut results = Vec::new();
        for (team_id, channel_id) in wanted {
            match core::channel_posts(&session, &team_id, &channel_id, dir.as_deref()) {
                Ok(posts) => results.push((channel_id, posts)),
                Err(error) => {
                    let _ = send.send(Err(error));
                    return;
                }
            }
        }
        let _ = send.send(Ok(results));
    });
    tx.wake_after(Duration::from_millis(40));
}

pub(super) fn poll(s: &mut App, tx: &mut Tx) -> bool {
    if s.kernel.slots.get(&TEAMS).session.is_none() { return false; }
    let notify_on = s.settings.teams_notify;
    let channels_notify = s.settings.teams_notify_channels;
    let mut changed = false;
    let mut errors: Vec<(&'static str, String)> = Vec::new();
    let mut close_overlay = false;
    let mut notifications: Vec<(String, String, String, String, String)> = Vec::new();
    {
        let slot = s.kernel.slots.get_mut(&TEAMS);
        if !slot.channels.follow_loaded {
            slot.channels.follow = slot.cache.as_ref().and_then(|cache| cache.load_json::<FollowState>(FOLLOW_CACHE)).unwrap_or_default();
            slot.channels.follow_loaded = true;
        }
        if !slot.channels.loaded && slot.channels.load_task.is_none() {
            if slot.channels.teams.is_empty()
                && let Some(cache) = &slot.cache
                && let Some(cached) = cache.load_json::<Vec<TeamSection>>(CHANNELS_CACHE)
            {
                slot.channels.teams = cached;
            }
            if let Some(dir) = synthetic_teams_dir() {
                if !dir.join("graph-teams.json").exists() && !dir.join("graph-teams-0.json").exists() {
                    slot.channels.loaded = true;
                } else {
                    start_load(slot, tx);
                }
            } else {
                start_load(slot, tx);
            }
        }
        if let Some(rx) = slot.channels.load_task.take() {
            match rx.try_recv() {
                Err(TryRecvError::Empty) => { slot.channels.load_task = Some(rx); tx.wake_after(Duration::from_millis(40)); }
                result => {
                    slot.channels.loaded = true;
                    match result.unwrap_or_else(|_| Err("Channels lookup interrupted.".to_string())) {
                        Ok(teams) => {
                            slot.channels.teams = teams;
                            slot.channels.error = None;
                            save_teams(slot);
                        }
                        Err(error) => slot.channels.error = Some(error),
                    }
                    changed = true;
                }
            }
        }
        if let Some(rx) = slot.channels.posts_task.take() {
            match rx.try_recv() {
                Err(TryRecvError::Empty) => { slot.channels.posts_task = Some(rx); tx.wake_after(Duration::from_millis(40)); }
                result => {
                    slot.channels.posts_loading = false;
                    match result.unwrap_or_else(|_| Err("Channel posts interrupted.".to_string())) {
                        Ok(posts) => {
                            slot.channels.posts = posts;
                            slot.channels.posts_error = None;
                        }
                        Err(error) => slot.channels.posts_error = Some(error),
                    }
                    changed = true;
                }
            }
        }
        if let Some(rx) = slot.channels.files_task.take() {
            match rx.try_recv() {
                Err(TryRecvError::Empty) => { slot.channels.files_task = Some(rx); tx.wake_after(Duration::from_millis(40)); }
                result => {
                    slot.channels.files_loaded = true;
                    match result.unwrap_or_else(|_| Err("Channel files interrupted.".to_string())) {
                        Ok(files) => slot.channels.files = files,
                        Err(error) => errors.push(("Could not load channel files", error)),
                    }
                    changed = true;
                }
            }
        }
        if let Some(rx) = slot.channels.write_task.take() {
            match rx.try_recv() {
                Err(TryRecvError::Empty) => { slot.channels.write_task = Some(rx); tx.wake_after(Duration::from_millis(40)); }
                result => {
                    match result.unwrap_or_else(|_| Err("Channel update interrupted.".to_string())) {
                        Ok(Done::Post(post)) => slot.channels.posts.push(post),
                        Ok(Done::Reply(parent, reply)) => {
                            if let Some(post) = slot.channels.posts.iter_mut().find(|post| post.id == parent) {
                                post.replies.push(reply);
                            }
                            slot.channels.reply_to = None;
                        }
                        Ok(Done::Team(team)) => {
                            slot.channels.teams.push(team);
                            save_teams(slot);
                        }
                        Ok(Done::Channel(team_id, channel)) => {
                            if let Some(team) = slot.channels.teams.iter_mut().find(|team| team.id == team_id) {
                                team.channels.push(channel);
                                save_teams(slot);
                            }
                        }
                        Ok(Done::Rename(team_id, channel_id, channel)) => {
                            if let Some(team) = slot.channels.teams.iter_mut().find(|team| team.id == team_id)
                                && let Some(existing) = team.channels.iter_mut().find(|item| item.id == channel_id)
                            {
                                existing.name = channel.name.clone();
                                save_teams(slot);
                            }
                            if slot.channels.channel_id.as_deref() == Some(channel_id.as_str()) {
                                slot.channels.channel_name = channel.name;
                            }
                        }
                        Ok(Done::Delete(team_id, channel_id)) => {
                            if let Some(team) = slot.channels.teams.iter_mut().find(|team| team.id == team_id) {
                                team.channels.retain(|channel| channel.id != channel_id);
                                save_teams(slot);
                            }
                            if slot.channels.channel_id.as_deref() == Some(channel_id.as_str()) {
                                slot.channels.open = false;
                                close_overlay = true;
                            }
                        }
                        Err(error) => errors.push(("Could not update the channel", error)),
                    }
                    changed = true;
                }
            }
        }
        let now = Instant::now();
        let due = slot.channels.refresh_due.is_none_or(|when| now >= when);
        if slot.channels.poll_task.is_none() && !slot.channels.follow.empty() && due && slot.channels.loaded {
            slot.channels.refresh_due = Some(now + channel_poll_interval());
            start_follow_poll(slot, tx);
        }
        let mut follow_result = None;
        if let Some(rx) = slot.channels.poll_task.take() {
            match rx.try_recv() {
                Err(TryRecvError::Empty) => { slot.channels.poll_task = Some(rx); tx.wake_after(Duration::from_millis(40)); }
                result => follow_result = Some(result.unwrap_or_else(|_| Err("Channel refresh interrupted.".to_string()))),
            }
        }
        if let Some(result) = follow_result {
            match result {
                Ok(pages) => {
                    let channel_names: HashMap<String, String> = slot.channels.teams.iter()
                        .flat_map(|team| team.channels.iter().map(|channel| (channel.id.clone(), channel.name.clone())))
                        .collect();
                    let allowed = notify_on && channels_notify;
                    for (channel_id, posts) in pages {
                        let muted = slot.channels.follow.muted.contains(&channel_id);
                        let name = channel_names.get(&channel_id).cloned().unwrap_or_else(|| channel_id.clone());
                        if let Some(seen) = slot.channels.follow.channels.get_mut(&channel_id) {
                            for post in &posts {
                                if !seen.contains(&post.id) {
                                    if allowed && !muted {
                                        notifications.push((channel_id.clone(), name.clone(), post.id.clone(), post.sender.clone(), preview_of(&post.html)));
                                    }
                                    seen.push(post.id.clone());
                                }
                            }
                        }
                        let keys: Vec<String> = slot.channels.follow.threads.keys()
                            .filter(|key| key.starts_with(&format!("{channel_id}::")))
                            .cloned().collect();
                        for key in keys {
                            let Some(parent_id) = key.split_once("::").map(|(_, parent)| parent.to_string()) else { continue };
                            let Some(post) = posts.iter().find(|post| post.id == parent_id) else { continue };
                            if let Some(seen) = slot.channels.follow.threads.get_mut(&key) {
                                for reply in &post.replies {
                                    if !seen.contains(&reply.id) {
                                        if allowed && !muted {
                                            notifications.push((channel_id.clone(), name.clone(), reply.id.clone(), reply.sender.clone(), preview_of(&reply.html)));
                                        }
                                        seen.push(reply.id.clone());
                                    }
                                }
                            }
                        }
                    }
                    save_follow(slot);
                    changed = true;
                }
                Err(error) => errors.push(("Could not refresh channels", error)),
            }
        }
        if !slot.channels.follow.empty() {
            tx.wake_after(Duration::from_millis(200));
        }
        if changed {
            slot.unread_version = slot.unread_version.wrapping_add(1);
        }
    }
    if close_overlay {
        s.on_overlay_closed(CHANNEL_OVERLAY_ID);
    }
    for (title, error) in errors {
        crate::status_toast::fail(s, title, &error);
    }
    for (channel_id, name, post_id, sender, preview) in notifications {
        emit_notification(s, &channel_id, &name, &post_id, &sender, &preview);
    }
    changed
}

fn action(p: &Pal, key: &str, label: &str) -> El {
    row().key(key.to_owned()).role("button").label(label.to_owned()).center().h(26.0)
        .radius(6.0).px(8.0).fill(p.layer1).hover(p.hover)
        .child(text(label.to_owned()).font(CAPTION).color(p.text))
}

pub(crate) fn section(s: &App, p: &Pal) -> Option<El> {
    s.kernel.slots.get(&TEAMS).session.as_ref()?;
    let slot = s.kernel.slots.get(&TEAMS);
    let state = &slot.channels;
    let mut block = col().key("teams-channels-section").w_full().gap(2.0).pt(6.0)
        .child(row().key("teams-channels-toggle").role("button").label("Teams and channels")
            .w_full().h(28.0).px(8.0).gap(6.0).center_y().radius(6.0).hover(p.hover)
            .on_press(|s: &mut App, tx: &mut Tx| {
                s.kernel.slots.get_mut(&TEAMS).channels.expanded = !s.kernel.slots.get(&TEAMS).channels.expanded;
                tx.instant();
            })
            .child(text("Teams and channels").font(CAPTION).color(p.muted).grow(1.0))
            .child(text(if state.expanded { "▾" } else { "▸" }).font(CAPTION).color(p.muted)));
    if !state.expanded {
        return Some(block);
    }
    if state.load_task.is_some() {
        block = block.child(text("Loading channels…").key("teams-channels-loading").font(CAPTION).color(p.muted).px(8.0));
    }
    if let Some(error) = &state.error {
        block = block.child(text(error.clone()).key("teams-channels-error").font(CAPTION).color(p.danger).px(8.0).wrap());
    }
    block = block.child(row().w_full().px(8.0).py(2.0)
        .child(action(p, "teams-channels-new-team", "New team").on_press(|s: &mut App, tx: &mut Tx| {
            open_editor(s, EditKind::Team, "", "teams-channels-new-team".to_string(), tx);
        })));
    if state.teams.is_empty() && state.load_task.is_none() && state.error.is_none() {
        block = block.child(text("No teams or channels").key("teams-channels-empty").font(CAPTION).color(p.muted).px(8.0));
    }
    for team in &state.teams {
        block = block.child(row().key(format!("teams-team-{}", team.id)).w_full().center_y().gap(6.0).px(8.0).py(2.0)
            .child(text(team.name.clone()).font(CAPTION).color(p.text).grow(1.0).truncate())
            .child(action(p, &format!("teams-new-channel-{}", team.id), "+ Channel").on_press({
                let team_id = team.id.clone();
                move |s: &mut App, tx: &mut Tx| {
                    open_editor(s, EditKind::Channel { team_id: team_id.clone() }, "", format!("teams-new-channel-{}", team_id), tx);
                }
            })));
        for channel in &team.channels {
            let (team_id, channel_id, name) = (team.id.clone(), channel.id.clone(), channel.name.clone());
            block = block.child(row().key(format!("teams-channel-{}", channel.id)).role("button")
                .label(format!("Open channel {name}")).w_full().h(28.0).px(22.0).center_y().radius(5.0).hover(p.hover)
                .on_press(move |s: &mut App, tx: &mut Tx| open_channel(s, tx, &team_id, &channel_id, &name))
                .child(text(channel.name.clone()).font(CAPTION).color(p.text).grow(1.0).truncate()));
        }
    }
    Some(block)
}

pub fn channel_dialog(s: &App, p: &Pal, cx: &Cx<App>) -> Vec<El> {
    let state = &s.kernel.slots.get(&TEAMS).channels;
    if !state.open { return Vec::new(); }
    let channel_id = state.channel_id.clone().unwrap_or_default();
    let team_id = state.team_id.clone().unwrap_or_default();
    let following = state.follow.channels.contains_key(&channel_id);
    let muted = state.follow.muted.contains(&channel_id);
    let tab = if state.tab.is_empty() { "posts" } else { state.tab.as_str() };
    let mut header = row().w_full().center_y().gap(6.0)
        .child(text(state.channel_name.clone()).key("teams-channel-title").font(BODY_MED).color(p.text).grow(1.0).truncate())
        .child(action(p, "teams-channel-follow", if following { "Unfollow" } else { "Follow" }).on_press(toggle_channel_follow))
        .child(action(p, "teams-channel-mute", if muted { "Unmute" } else { "Mute" }).on_press(toggle_channel_mute))
        .child(action(p, "teams-channel-rename", "Rename").on_press({
            let channel_name = state.channel_name.clone();
            let team_id = team_id.clone();
            let channel_id = channel_id.clone();
            move |s: &mut App, tx: &mut Tx| {
                open_editor(s, EditKind::Rename { team_id: team_id.clone(), channel_id: channel_id.clone() }, &channel_name, "teams-channel-rename".to_string(), tx);
            }
        }))
        .child(action(p, "teams-channel-delete", "Delete").on_press(|s: &mut App, tx: &mut Tx| open_delete(s, tx)))
        .child(action(p, "teams-channel-close", "Close").on_press(close_channel));
    let tabs = row().w_full().gap(6.0)
        .child(action(p, "teams-channel-tab-posts", "Posts").on_press(|s: &mut App, tx: &mut Tx| {
            s.kernel.slots.get_mut(&TEAMS).channels.tab = "posts".to_string();
            tx.instant();
        }))
        .child(action(p, "teams-channel-tab-files", "Files").on_press(|s: &mut App, tx: &mut Tx| {
            let slot = s.kernel.slots.get_mut(&TEAMS);
            slot.channels.tab = "files".to_string();
            let needs = !slot.channels.files_loaded && slot.channels.files_task.is_none();
            let team = slot.channels.team_id.clone().unwrap_or_default();
            let channel = slot.channels.channel_id.clone().unwrap_or_default();
            if needs { start_files(s, tx, team, channel); }
            tx.instant();
        }));
    let mut card = widgets::dialog_card(p, widgets::DialogKind::List)
        .key("teams-channel-dialog").label(state.channel_name.clone()).modal_tx(true, close_channel)
        .padding(16.0).gap(10.0).child(header).child(tabs);
    if tab == "files" {
        if state.files_task.is_some() {
            card = card.child(text("Loading files…").key("teams-channel-files-loading").font(BODY).color(p.muted));
        } else if state.files.is_empty() {
            card = card.child(text("No files in this channel").key("teams-channel-files-empty").font(BODY).color(p.muted));
        } else {
            let mut list = col().w_full().gap(4.0);
            for file in &state.files {
                let name = file.name.clone();
                let url = file.web_url.clone();
                let id = file.id.clone();
                list = list.child(row().key(format!("teams-channel-file-{id}")).role("button").label(format!("Open file {name}"))
                    .w_full().center_y().gap(8.0).padding(8.0).radius(6.0).fill(p.layer1).hover(p.hover)
                    .on_press(move |s: &mut App, tx: &mut Tx| {
                        if teams_core::client::file_preview::is_previewable(&name) && url.starts_with("https://") {
                            super::file_preview::open(s, tx, name.clone(), url.clone());
                        } else if url.starts_with("https://") {
                            crate::open_in::open_external(tx, &url);
                        }
                    })
                    .child(text(file.name.clone()).font(BODY).color(p.text).grow(1.0).truncate())
                    .child(text(format!("{} B", file.size)).font(CAPTION).color(p.muted)));
            }
            card = card.child(list);
        }
    } else {
        if state.posts_loading {
            card = card.child(text("Loading posts…").key("teams-channel-posts-loading").font(BODY).color(p.muted));
        } else if let Some(error) = &state.posts_error {
            card = card.child(text(error.clone()).key("teams-channel-posts-error").font(BODY).color(p.danger).wrap());
        } else if state.posts.is_empty() {
            card = card.child(text("No posts yet").key("teams-channel-posts-empty").font(BODY).color(p.muted));
        }
        let mut list = col().w_full().gap(6.0).max_h(360.0).shrink();
        for post in &state.posts {
            let thread_followed = state.follow.threads.contains_key(&follow_key(&channel_id, &post.id));
            let post_id = post.id.clone();
            let sender = if post.sender.is_empty() { "Someone".to_string() } else { post.sender.clone() };
            let body = preview_of(&post.html);
            let mut post_row = col().key(format!("teams-channel-post-{}", post.id)).w_full().gap(4.0)
                .padding(8.0).radius(6.0).fill(p.layer1)
                .child(text(format!("{sender}: {body}")).font(BODY).color(p.text).wrap())
                .child(row().gap(6.0)
                    .child(action(p, &format!("teams-channel-reply-{}", post.id), "Reply").on_press({
                        let post_id = post_id.clone();
                        move |s: &mut App, tx: &mut Tx| {
                            s.kernel.slots.get_mut(&TEAMS).channels.reply_to = Some(post_id.clone());
                            tx.instant();
                        }
                    }))
                    .child(action(p, &format!("teams-channel-follow-thread-{}", post.id), if thread_followed { "Unfollow thread" } else { "Follow thread" }).on_press({
                        let post_id = post_id.clone();
                        move |s: &mut App, tx: &mut Tx| toggle_thread_follow(s, tx, &post_id)
                    })));
            for reply in &post.replies {
                let sender = if reply.sender.is_empty() { "Someone".to_string() } else { reply.sender.clone() };
                post_row = post_row.child(row().key(format!("teams-channel-reply-{}", reply.id)).w_full().pl(16.0)
                    .child(text(format!("{sender}: {}", preview_of(&reply.html))).font(BODY).color(p.muted).wrap()));
            }
            list = list.child(post_row);
        }
        if !state.posts.is_empty() { card = card.child(list); }
        if let Some(parent) = &state.reply_to {
            card = card.child(row().key("teams-channel-reply-banner").w_full().center_y().gap(6.0).px(8.0).py(4.0).radius(5.0).fill(p.layer1)
                .child(text(format!("Replying to {parent}")).font(CAPTION).color(p.text).grow(1.0).truncate())
                .child(action(p, "teams-channel-reply-cancel", "Cancel").on_press(|s: &mut App, tx: &mut Tx| {
                    s.kernel.slots.get_mut(&TEAMS).channels.reply_to = None;
                    tx.instant();
                })));
        }
        let composer = TextInput::new(&state.compose).width(None).height(28.0)
            .placeholder("Write a channel post").label("Write a channel post").spellcheck(false).plain()
            .on_edit_opt(|s: &mut App| Some(&mut s.kernel.slots.get_mut(&TEAMS).channels.compose))
            .build(&opencode_ui::palette::kit(p)).key("teams-channel-composer").radius(6.0).fill(p.layer1);
        card = card.child(row().w_full().gap(6.0).center_y()
            .child(composer.grow(1.0).shrink())
            .child(action(p, "teams-channel-send", "Post").on_press(send_channel)));
    }
    widgets::sized_modal("teams-channel-view", p, widgets::DialogSize::Large, widgets::Fit::Anchored,
        widgets::dialog_window(cx, s.effective_zoom()), card)
}
