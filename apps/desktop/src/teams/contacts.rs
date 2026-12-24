use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

use opencode_kernel::AppOverlays;
use opencode_ui::widgets;
use rune::{Cx, El, Tx, col, row, text};
use rune_kit::ScrollBar;

use teams_core::client::Contact;

use super::lanes::synthetic_teams_dir;
use super::{BODY, BODY_MED, CAPTION, TEAMS};
use crate::App;
use crate::palette::Pal;

pub const CONTACTS_OVERLAY_ID: &str = "dialog.teams_contacts";

#[derive(Default)]
pub(super) struct State {
    open: bool,
    loaded: bool,
    items: Vec<Contact>,
    task: Option<Receiver<Result<Vec<Contact>, String>>>,
    error: Option<String>,
}

pub(super) fn reset(s: &mut App) {
    let state = &mut s.kernel.slots.get_mut(&TEAMS).contacts;
    if std::mem::take(&mut state.open) {
        s.on_overlay_closed(CONTACTS_OVERLAY_ID);
    }
}

pub fn close_contacts(s: &mut App, tx: &mut Tx) {
    s.kernel.slots.get_mut(&TEAMS).contacts.open = false;
    s.on_overlay_closed(CONTACTS_OVERLAY_ID);
    tx.instant();
}

fn control(p: &Pal, key: &str, label: &str) -> El {
    row()
        .key(key)
        .role("button")
        .label(label)
        .center()
        .h(26.0)
        .radius(6.0)
        .px(9.0)
        .fill(p.layer1)
        .hover(p.hover)
    .child(text(label).font(CAPTION).color(p.text))
}

pub(super) fn button(s: &App, p: &Pal) -> Option<El> {
    s.kernel.slots.get(&TEAMS).session.as_ref()?;
    Some(control(p, "teams-contacts", "Contacts").on_press(|s: &mut App, tx: &mut Tx| {
        let state = &mut s.kernel.slots.get_mut(&TEAMS).contacts;
        state.open = true;
        state.loaded = false;
        state.error = None;
        s.on_overlay_opened(CONTACTS_OVERLAY_ID, tx.focused().map(str::to_owned));
        tx.instant();
    }))
}

pub(super) fn poll(s: &mut App, tx: &mut Tx) -> bool {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    if slot.session.is_none() {
        return false;
    }
    let state = &mut slot.contacts;
    if let Some(rx) = &state.task {
        match rx.try_recv() {
            Err(TryRecvError::Empty) => {
                tx.wake_after(Duration::from_millis(40));
                return false;
            }
            result => {
                state.task = None;
                state.loaded = true;
                match result.unwrap_or_else(|_| Err("Contacts lookup interrupted.".into())) {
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
    if !state.open || state.loaded {
        return false;
    }
    let Some(session) = slot.session.clone() else { return false };
    let dir = synthetic_teams_dir();
    let (send, recv) = channel();
    state.task = Some(recv);
    state.error = None;
    std::thread::spawn(move || {
        let _ = send.send(teams_core::client::fetch_contacts(&session, dir.as_deref()));
    });
    tx.wake_after(Duration::from_millis(40));
    true
}

pub fn contacts_dialog(s: &App, p: &Pal, cx: &Cx<App>) -> Vec<El> {
    let state = &s.kernel.slots.get(&TEAMS).contacts;
    if !state.open {
        return Vec::new();
    }
    let mut card = widgets::dialog_card(p, widgets::DialogKind::List)
        .key("teams-contacts-dialog")
        .label("Contacts")
        .modal_tx(true, close_contacts)
        .padding(16.0)
        .gap(12.0)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(8.0)
                .child(text("Contacts").font(BODY_MED).color(p.text).grow(1.0))
                .child(control(p, "teams-contacts-refresh", "Refresh").on_press(|s: &mut App, tx: &mut Tx| {
                    let state = &mut s.kernel.slots.get_mut(&TEAMS).contacts;
                    state.loaded = false;
                    state.error = None;
                    tx.instant();
                }))
                .child(control(p, "teams-contacts-close", "Close").on_press(close_contacts)),
        );
    if state.task.is_some() {
        card = card.child(text("Loading contacts…").key("teams-contacts-loading").font(BODY).color(p.muted));
    } else if let Some(error) = &state.error {
        card = card.child(text(error.clone()).key("teams-contacts-error").font(BODY).color(p.danger).wrap());
    } else if state.items.is_empty() {
        card = card.child(text("No contacts found").key("teams-contacts-empty").font(BODY).color(p.muted));
    } else {
        let mut rows = col().w_full().gap(6.0).max_h(440.0).shrink();
        for contact in &state.items {
            let detail = [contact.email.clone(), contact.job_title.clone()]
                .into_iter()
                .filter(|value| !value.is_empty())
                .collect::<Vec<_>>()
                .join(" · ");
            rows = rows.child(
                row()
                    .key(format!("teams-contact-{}", contact.id))
                    .w_full()
                    .center_y()
                    .gap(10.0)
                    .radius(6.0)
                    .padding(8.0)
                    .fill(p.layer1)
                    .child(
                        col()
                            .grow(1.0)
                            .shrink()
                            .gap(2.0)
                            .child(text(contact.display_name.clone()).font(BODY_MED).color(p.text).truncate())
                            .children((!detail.is_empty()).then(|| text(detail).font(CAPTION).color(p.muted).truncate())),
                    ),
            );
        }
        card = card.child(rows.scroll_bar_hover("teams-contacts-scroll"));
    }
    widgets::sized_modal(
        "teams-contacts-view",
        p,
        widgets::DialogSize::Large,
        widgets::Fit::Anchored,
        widgets::dialog_window(cx, s.effective_zoom()),
        card,
    )
}
