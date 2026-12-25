use std::path::Path;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

use opencode_i18n::t;
use opencode_kit::model::Attachment;
use rune::{El, SurfaceFit, Tx, col, el, row, text};
use session_view::composer::attachments;
use teams_core::client::{self, Uploaded};

use super::composer::active_session_id;
use super::lanes::synthetic_teams_dir;
use super::{BODY_MED, CAPTION, TEAMS};
use crate::App;
use crate::palette::Pal;

enum Event {
    Progress(u8),
    Finished(Result<Uploaded, String>),
}

enum State {
    Running(Receiver<Event>, u8),
    Ready(Uploaded),
    Failed(String),
}

pub(super) struct Upload {
    file: Attachment,
    state: State,
    attempt: usize,
    alt: rune::TextEdit,
}

fn current(s: &App) -> &[Upload] {
    active_session_id(s).and_then(|id| s.kernel.slots.get(&TEAMS).uploads.get(id))
        .map(Vec::as_slice).unwrap_or_default()
}

pub(crate) fn has_uploads(s: &App) -> bool {
    !current(s).is_empty() || super::gif::draft(s).is_some()
}

pub(crate) fn blocked(s: &App) -> bool {
    current(s).iter().any(|upload| !matches!(upload.state, State::Ready(_)))
}

pub(super) fn ready(s: &App, sid: &str) -> Option<Vec<Uploaded>> {
    s.kernel.slots.get(&TEAMS).uploads.get(sid).into_iter().flatten().map(|upload| {
        match &upload.state {
            State::Ready(Uploaded::Image { id, url, .. }) => Some(Uploaded::Image {
                id: id.clone(),
                url: url.clone(),
                alt: upload.alt.text.trim().to_string(),
            }),
            State::Ready(attachment) => Some(attachment.clone()),
            _ => None,
        }
    }).collect()
}

pub(crate) fn button(p: &Pal) -> El {
    session_view::composer::attach_button::<App>(p).key("teams-attach")
        .label(t!("rune.teams.attachFiles")).help(t!("rune.teams.browseComputer"))
}

pub(crate) fn pick(s: &mut App, tx: &mut Tx) {
    let Some(sid) = active_session_id(s).map(str::to_owned) else { return };
    if let Some(dir) = synthetic_teams_dir() {
        if let Ok(path) = std::fs::read_to_string(dir.join("picked-file")) {
            attach_path(s, &dir.join(attachments::name_of(Path::new(path.trim()))));
            tx.focus("prompt", false);
            tx.follow_edge();
        }
        return;
    }
    let options = rune::FileDialogOptions { title: t!("rune.teams.browseComputer").to_owned(), ..Default::default() };
    tx.open_file(options, move |s: &mut App, result, tx| {
        if active_session_id(s) != Some(&sid) { return; }
        match result {
            Ok(Some(path)) => {
                attach_path(s, &path);
                tx.focus("prompt", false);
                tx.follow_edge();
            }
            Err(_) => crate::status_toast::fail(s, "Could not open file picker", ""),
            Ok(None) => {}
        }
    });
}

pub(crate) fn attach_path(s: &mut App, path: &Path) {
    let image = attachments::native_mime(path).is_some_and(|mime| mime.starts_with("image/"));
    let limit = if image { attachments::MAX_BYTES } else { client::MAX_CHAT_FILE_BYTES };
    if !path.metadata().is_ok_and(|m| m.is_file() && m.len() > 0 && m.len() <= limit as u64) {
        return crate::status_toast::fail(s, "Cannot attach this file", "Choose a nonempty file up to 10 MB or an image up to 20 MB.");
    }
    match std::fs::read(path) {
        Ok(bytes) if bytes.len() <= limit => attach(s, Attachment {
            name: attachments::name_of(path), mime: attachments::mime_for(path, &bytes).into(),
            bytes: bytes.into(), media: None,
        }),
        _ => crate::status_toast::fail(s, "Cannot read file", attachments::name_of(path)),
    }
}

pub(crate) fn attach(s: &mut App, file: Attachment) {
    let Some(sid) = active_session_id(s).map(str::to_owned) else { return };
    if file.is_image() && !attachments::valid_image_bytes(&file.mime, &file.bytes) {
        return crate::status_toast::fail(s, "Cannot attach this image", "Choose an image up to 20 MB.");
    }
    if s.kernel.slots.get(&TEAMS).editing.as_ref().is_some_and(|(id, ..)| id == &sid) {
        return crate::status_toast::say(s, "Finish editing before attaching a file", "");
    }
    if current(s).iter().any(|upload| upload.file.name == file.name && upload.file.bytes == file.bytes) {
        return crate::status_toast::say(s, "Already attached", file.name);
    }
    start(s, &sid, file, 0, current(s).len());
}

fn start(s: &mut App, sid: &str, file: Attachment, attempt: usize, index: usize) {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let (Some(session), Some(chat), Some(cache)) = (
        slot.session.clone(), slot.chat_by_session.get(sid).cloned(), slot.cache.clone(),
    ) else { return };
    let synthetic = synthetic_teams_dir();
    let (sender, receiver) = channel();
    slot.uploads.entry(sid.to_owned()).or_default().insert(index, Upload { file: file.clone(), state: State::Running(receiver, 0), attempt, alt: rune::TextEdit::new("") });
    std::thread::spawn(move || {
        let progress = |percent| sender.send(Event::Progress(percent)).is_ok();
        let result = if file.is_image() {
            client::upload_image(&session, &chat, &file.bytes, synthetic.as_deref(), attempt, progress)
        } else if let Some(roster) = cache.load_chats().iter().find(|entry| entry.id == chat) {
            client::upload_file(&session, roster, &file.name, &file.bytes, synthetic.as_deref(), attempt, progress)
        } else {
            Err("Cannot verify this chat".into())
        };
        if let Ok(Uploaded::Image { url, .. }) = &result {
            let _ = cache.save_image(url, &file.bytes);
        }
        let _ = sender.send(Event::Finished(result));
    });
}

pub(super) fn poll(s: &mut App, tx: &mut Tx) -> bool {
    if !s.kernel.slots.get(&TEAMS).uploads.values().flatten().any(|u| matches!(u.state, State::Running(..))) {
        return false;
    }
    let mut changed = false;
    for upload in s.kernel.slots.get_mut(&TEAMS).uploads.values_mut().flatten() {
        while let State::Running(receiver, percent) = &mut upload.state {
            match receiver.try_recv() {
                Ok(Event::Progress(value)) => {
                    changed |= *percent != value;
                    *percent = value;
                    continue;
                }
                Ok(Event::Finished(Ok(result))) => upload.state = State::Ready(result),
                Ok(Event::Finished(Err(error))) => upload.state = State::Failed(error),
                Err(TryRecvError::Disconnected) => upload.state = State::Failed("Upload interrupted".into()),
                Err(TryRecvError::Empty) => {
                    tx.wake_after(Duration::from_millis(50));
                    break;
                }
            }
            changed = true;
        }
    }
    changed
}

fn remove(s: &mut App, id: &str, retry: bool) {
    let Some(sid) = active_session_id(s).map(str::to_owned) else { return };
    let Some(entries) = s.kernel.slots.get_mut(&TEAMS).uploads.get_mut(&sid) else { return };
    let Some(index) = entries.iter().position(|u| session_view::images::identity(&u.file) == id) else { return };
    let upload = entries.remove(index);
    if retry {
        start(s, &sid, upload.file, upload.attempt + 1, index);
    }
}

pub(crate) fn chips(s: &App, p: &Pal) -> Vec<El> {
    current(s).iter().enumerate().map(|(index, upload)| {
        let file = &upload.file;
        let id = session_view::images::identity(file);
        let mut chip = row().key(format!("teams-attachment-{index}")).h(if file.is_image() { 78.0 } else { 58.0 }).px(8.0)
            .radius(6.0).center_y().gap(8.0).fill(p.layer2);
        if file.is_image() && let Some(image) = s.composer_ext.attach.store.image_sized(file, 128.0).filter(|img| img.error().is_none()) {
            chip = chip.child(el().key("teams-upload-thumb").size(58.0, 42.0).radius(4.0).pixels_fit(image.pixels(), SurfaceFit::Fill));
        }
        let (status, action) = match &upload.state {
            State::Running(_, percent) => (t!("rune.teams.uploadingPercent", percent = percent), t!("rune.teams.cancelUpload").to_owned()),
            State::Ready(_) => (t!("rune.teams.readyToSend").to_owned(), t!("rune.teams.remove").to_owned()),
            State::Failed(error) => (error.clone(), t!("rune.teams.remove").to_owned()),
        };
        let mut details = col().w(146.0).gap(4.0)
            .child(text(file.name.clone()).font(BODY_MED).color(p.text).truncate())
            .child(text(status).font(CAPTION).color(p.muted).truncate());
        if file.is_image() {
            let alt_index = index;
            let alt = rune_kit::TextInput::new(&upload.alt)
                .placeholder(t!("rune.teams.altText"))
                .label(t!("rune.teams.altText"))
                .spellcheck(false)
                .width(None)
                .height(24.0)
                .plain()
                .on_edit_opt(move |s: &mut App| {
                    let sid = active_session_id(s)?.to_string();
                    Some(&mut s.kernel.slots.get_mut(&TEAMS).uploads.get_mut(&sid)?.get_mut(alt_index)?.alt)
                })
                .build(&opencode_ui::palette::kit(p))
                .key(format!("teams-upload-alt-{index}"))
                .radius(4.0)
                .fill(p.bg_base);
            details = details.child(alt);
        }
        chip = chip.child(details);
        if matches!(upload.state, State::Failed(_)) {
            let retry_id = id.clone();
            chip = chip.child(row().key(format!("teams-upload-retry-{index}")).role("button").label(t!("rune.teams.retryUpload"))
                .h(28.0).px(6.0).center().radius(5.0).hover(p.hover)
                .on_press(move |s: &mut App, _: &mut Tx| remove(s, &retry_id, true))
                .child(text(t!("rune.teams.retryUpload")).font(CAPTION).color(p.info)));
        }
        chip.child(row().key(format!("teams-upload-remove-{index}")).role("button").label(action.clone())
            .h(28.0).px(6.0).center().radius(5.0).hover(p.hover)
            .on_press(move |s: &mut App, _: &mut Tx| remove(s, &id, false))
            .child(text(action).font(CAPTION).color(p.text)))
    }).chain(super::gif::chip(s, p)).collect()
}
