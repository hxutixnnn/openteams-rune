use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

use opencode_kernel::AppOverlays;
use opencode_ui::widgets;
use opencode_i18n::t;
use rune::{Cx, El, Tx, col, row, text};

use teams_core::client::file_preview::{FilePreview, PreviewBody, fetch_preview};

use super::lanes::synthetic_teams_dir;
use super::{BODY, BODY_MED, CAPTION, TEAMS};
use crate::App;
use crate::palette::Pal;

pub const FILE_PREVIEW_OVERLAY_ID: &str = "dialog.teams_file_preview";

#[derive(Default)]
pub(super) struct State {
    open: bool,
    loading: bool,
    name: String,
    preview: Option<FilePreview>,
    error: Option<String>,
    task: Option<Receiver<Result<FilePreview, String>>>,
}

pub(super) fn reset(s: &mut App) {
    let state = &mut s.kernel.slots.get_mut(&TEAMS).file_preview;
    if std::mem::take(&mut state.open) {
        s.on_overlay_closed(FILE_PREVIEW_OVERLAY_ID);
    }
}

pub fn close_file_preview(s: &mut App, tx: &mut Tx) {
    let state = &mut s.kernel.slots.get_mut(&TEAMS).file_preview;
    state.open = false;
    state.task = None;
    s.on_overlay_closed(FILE_PREVIEW_OVERLAY_ID);
    tx.instant();
}

pub(super) fn open(s: &mut App, tx: &mut Tx, name: String, url: String) {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let Some(session) = slot.session.clone() else { return };
    let (send, recv) = channel();
    let dir = synthetic_teams_dir();
    let state = &mut slot.file_preview;
    state.open = true;
    state.loading = true;
    state.name = name.clone();
    state.preview = None;
    state.error = None;
    state.task = Some(recv);
    s.on_overlay_opened(FILE_PREVIEW_OVERLAY_ID, tx.focused().map(str::to_owned));
    std::thread::spawn(move || {
        let _ = send.send(fetch_preview(&session, &name, &url, dir.as_deref()));
    });
    tx.wake_after(Duration::from_millis(40));
    tx.instant();
}

pub(super) fn poll(s: &mut App, tx: &mut Tx) -> bool {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let result = {
        let Some(rx) = &slot.file_preview.task else { return false };
        match rx.try_recv() {
            Err(TryRecvError::Empty) => {
                tx.wake_after(Duration::from_millis(40));
                return false;
            }
            Err(TryRecvError::Disconnected) => Some(Err("Preview interrupted.".to_string())),
            Ok(result) => Some(result),
        }
    };
    let state = &mut slot.file_preview;
    state.task = None;
    state.loading = false;
    match result.unwrap_or_else(|| Err("Preview interrupted.".to_string())) {
        Ok(preview) => state.preview = Some(preview),
        Err(error) => state.error = Some(error),
    }
    true
}

fn action(p: &Pal, key: &str, label: &str) -> El {
    row().key(key).role("button").label(label).center().h(28.0).px(9.0).radius(6.0)
        .fill(p.layer1).hover(p.hover).child(text(label).font(CAPTION).color(p.text))
}

pub fn file_preview_dialog(s: &App, p: &Pal, cx: &Cx<App>) -> Vec<El> {
    let state = &s.kernel.slots.get(&TEAMS).file_preview;
    if !state.open {
        return Vec::new();
    }
    let mut card = widgets::dialog_card(p, widgets::DialogKind::Form)
        .key("teams-file-preview")
        .label(state.name.clone())
        .modal_tx(true, close_file_preview)
        .padding(16.0)
        .gap(12.0)
        .child(
            row().w_full().center_y().gap(8.0)
                .child(text(state.name.clone()).font(BODY_MED).color(p.text).grow(1.0).truncate())
                .child(action(p, "teams-file-preview-close", t!("common.close")).on_press(close_file_preview)),
        );
    if state.loading {
        card = card.child(text(t!("rune.teams.loadingPreview")).key("teams-file-preview-loading").font(BODY).color(p.muted));
    } else if let Some(error) = &state.error {
        card = card.child(text(error.clone()).key("teams-file-preview-error").font(BODY).color(p.danger).wrap());
    } else if let Some(preview) = &state.preview {
        match &preview.body {
            PreviewBody::Text(content) => {
                card = card.child(
                    col().key("teams-file-preview-text").w_full().max_h(460.0).padding(10.0).radius(6.0).fill(p.layer1)
                        .child(text(content.clone()).font(BODY).color(p.text).wrap()),
                );
            }
            PreviewBody::Image(bytes) => {
                let file = opencode_kit::model::Attachment {
                    mime: preview.mime.clone(),
                    name: preview.name.clone(),
                    bytes: bytes.clone().into(),
                    media: None,
                };
                let image = s.composer_ext.attach.store.image_sized(&file, 420.0)
                    .filter(|image| image.error().is_none())
                    .map(|image| rune::el().key("teams-file-preview-image").size(480.0, 360.0).pixels_fit(image.pixels(), rune::SurfaceFit::Fit));
                card = card.child(image.unwrap_or_else(|| {
                    text(t!("rune.teams.couldNotDecodeImage")).key("teams-file-preview-error").font(BODY).color(p.danger)
                }));
            }
        }
    }
    widgets::sized_modal(
        "teams-file-preview-view",
        p,
        widgets::DialogSize::Large,
        widgets::Fit::Anchored,
        widgets::dialog_window(cx, s.effective_zoom()),
        card,
    )
}
