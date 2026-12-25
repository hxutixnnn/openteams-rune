use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

use opencode_i18n::t;
use rune::{El, Tx, col, row, text};

use super::images::{PHOTO_DIR, photo_scope};
use super::lanes::synthetic_teams_dir;
use super::{CAPTION, TEAMS};
use crate::App;
use crate::palette::Pal;

#[derive(Default)]
pub(super) struct State {
    busy: bool,
    error: Option<String>,
    updated: bool,
    task: Option<Receiver<Result<(), String>>>,
}

pub(super) fn reset(s: &mut App) {
    s.kernel.slots.get_mut(&TEAMS).profile_photo = State::default();
}

fn start(s: &mut App, tx: &mut Tx, path: std::path::PathBuf) {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    if slot.profile_photo.busy {
        return;
    }
    let Some(session) = slot.session.clone() else { return };
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(_) => {
            slot.profile_photo.error = Some("Could not read the chosen image.".to_string());
            tx.instant();
            return;
        }
    };
    let (send, recv) = channel();
    slot.profile_photo.busy = true;
    slot.profile_photo.error = None;
    slot.profile_photo.updated = false;
    slot.profile_photo.task = Some(recv);
    let dir = synthetic_teams_dir();
    std::thread::spawn(move || {
        let _ = send.send(teams_core::client::profile::update_photo(&session, &bytes, dir.as_deref()));
    });
    tx.wake_after(Duration::from_millis(40));
    tx.instant();
}

fn pick(s: &mut App, tx: &mut Tx) {
    if s.kernel.slots.get(&TEAMS).profile_photo.busy {
        return;
    }
    let options = rune::FileDialogOptions { title: "Choose a profile picture".into(), ..Default::default() };
    tx.open_file(options, |s: &mut App, result, tx| match result {
        Ok(Some(path)) => start(s, tx, path),
        Err(_) => {
            let state = &mut s.kernel.slots.get_mut(&TEAMS).profile_photo;
            state.error = Some("Could not open the file picker.".to_string());
            tx.instant();
        }
        Ok(None) => {}
    });
}

pub(super) fn row_control(s: &App, p: &Pal) -> El {
    let state = &s.kernel.slots.get(&TEAMS).profile_photo;
    let label = if state.busy { t!("rune.teams.updatingProfilePicture") } else { t!("rune.teams.changeProfilePicture") };
    let mut card = col().w_full().gap(4.0).child(
        row().key("teams-profile-photo").role("button").label(label).h(28.0).px(9.0).radius(6.0)
            .fill(p.layer1).hover(p.hover).center()
            .on_press(pick)
            .child(text(label).font(CAPTION).color(p.text)),
    );
    if let Some(error) = &state.error {
        card = card.child(text(error.clone()).key("teams-profile-photo-error").font(CAPTION).color(p.danger).wrap());
    } else if state.updated {
        card = card.child(text(t!("rune.teams.profilePictureUpdated")).key("teams-profile-photo-status").font(CAPTION).color(p.info));
    }
    card
}

pub(super) fn poll(s: &mut App, tx: &mut Tx) -> bool {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let result = {
        let Some(rx) = &slot.profile_photo.task else { return false };
        match rx.try_recv() {
            Err(TryRecvError::Empty) => {
                tx.wake_after(Duration::from_millis(40));
                return false;
            }
            Err(TryRecvError::Disconnected) => Some(Err("Profile picture update interrupted.".to_string())),
            Ok(result) => Some(result),
        }
    };
    slot.profile_photo.task = None;
    slot.profile_photo.busy = false;
    match result.unwrap_or_else(|| Err("Profile picture update interrupted.".to_string())) {
        Ok(()) => {
            slot.profile_photo.updated = true;
            let key = slot.session.as_ref().map(|session| format!("photo:{}", session.account_id.to_ascii_lowercase()));
            let scope = photo_scope(slot.session.as_ref());
            if let (Some(cache), Some(key)) = (&slot.cache, &key) {
                teams_core::avatars::forget(cache, key);
            }
            if let Some(key) = key {
                s.composer_ext.attach.store.markdown.forget(Some(&format!("{PHOTO_DIR}{scope}:{key}")), "avatar.jpg");
            }
            crate::status_toast::succeed(s, t!("rune.teams.profilePictureUpdated"), "");
        }
        Err(error) => {
            slot.profile_photo.error = Some(error.clone());
            crate::status_toast::fail(s, t!("rune.teams.profilePictureNotUpdated"), &error);
        }
    }
    true
}
