use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

use opencode_kernel::AppOverlays;
use opencode_ui::widgets;
use rune::{Cx, El, TextEdit, Tx, col, row, text};
use rune_kit::{ScrollBar, TextInput};
use session_view::composer::ComposerHost as _;

use teams_core::client::Contact;
use teams_core::client::invitations::{self, Invitation};

use super::composer::active_session_id;
use super::lanes::synthetic_teams_dir;
use super::{BODY, BODY_MED, CAPTION, TEAMS};
use crate::App;
use crate::palette::Pal;

pub const CONTACTS_OVERLAY_ID: &str = "dialog.teams_contacts";

#[derive(Clone)]
struct Share {
    contact: Contact,
    email: bool,
    phone: bool,
    title: bool,
}

impl Share {
    fn from_contact(contact: &Contact) -> Self {
        Self {
            contact: contact.clone(),
            email: !contact.email.trim().is_empty(),
            phone: !contact.phones.is_empty(),
            title: !contact.job_title.trim().is_empty(),
        }
    }

    fn text(&self) -> String {
        let clean = |value: &str| -> String {
            value.chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>()
                .split_whitespace().collect::<Vec<_>>().join(" ").chars().take(300).collect()
        };
        let name = clean(&self.contact.display_name);
        let mut lines = vec![format!("Contact: {name}")];
        if self.email && !self.contact.email.trim().is_empty() {
            lines.push(format!("Email: {}", clean(&self.contact.email)));
        }
        if self.phone {
            let phones: Vec<String> = self.contact.phones.iter().map(|phone| clean(phone))
                .filter(|phone| !phone.is_empty()).collect();
            if !phones.is_empty() {
                lines.push(format!("Phone: {}", phones.join(", ")));
            }
        }
        if self.title && !self.contact.job_title.trim().is_empty() {
            lines.push(format!("Title: {}", clean(&self.contact.job_title)));
        }
        lines.join("\n")
    }
}

#[derive(Default)]
struct Invite {
    email: TextEdit,
    error: Option<String>,
    task: Option<Receiver<Result<Invitation, String>>>,
    result: Option<Invitation>,
}

#[derive(Default)]
pub(super) struct State {
    open: bool,
    loaded: bool,
    items: Vec<Contact>,
    share: Option<Share>,
    invite: Option<Invite>,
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
    let state = &mut s.kernel.slots.get_mut(&TEAMS).contacts;
    state.open = false;
    state.share = None;
    state.invite = None;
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
        state.share = None;
        state.invite = None;
        s.on_overlay_opened(CONTACTS_OVERLAY_ID, tx.focused().map(str::to_owned));
        tx.instant();
    }))
}

fn start_invite(s: &mut App, tx: &mut Tx) {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let Some(session) = slot.session.clone() else { return };
    let Some(invite) = &mut slot.contacts.invite else { return };
    if invite.task.is_some() { return; }
    let email = invite.email.text.trim().to_string();
    let dir = synthetic_teams_dir();
    let (send, recv) = channel();
    invite.task = Some(recv);
    invite.error = None;
    invite.result = None;
    std::thread::spawn(move || {
        let _ = send.send(invitations::invite_guest(&session, &email, dir.as_deref()));
    });
    tx.wake_after(Duration::from_millis(40));
    tx.instant();
}

pub(super) fn poll(s: &mut App, tx: &mut Tx) -> bool {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    if slot.session.is_none() {
        return false;
    }
    let state = &mut slot.contacts;
    if let Some(invite) = &mut state.invite && let Some(rx) = &invite.task {
        match rx.try_recv() {
            Err(TryRecvError::Empty) => {
                tx.wake_after(Duration::from_millis(40));
                return false;
            }
            result => {
                invite.task = None;
                match result.unwrap_or_else(|_| Err("Invitation interrupted.".into())) {
                    Ok(invitation) => {
                        invite.result = Some(invitation);
                        invite.error = None;
                    }
                    Err(error) => invite.error = Some(error),
                }
                return true;
            }
        }
    }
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
                .child(control(p, "teams-guest-invite", "Invite guest").on_press(|s: &mut App, tx: &mut Tx| {
                    s.kernel.slots.get_mut(&TEAMS).contacts.invite = Some(Invite::default());
                    tx.instant();
                }))
                .child(control(p, "teams-contacts-refresh", "Refresh").on_press(|s: &mut App, tx: &mut Tx| {
                    let state = &mut s.kernel.slots.get_mut(&TEAMS).contacts;
                    state.loaded = false;
                    state.error = None;
                    tx.instant();
                }))
                .child(control(p, "teams-contacts-close", "Close").on_press(close_contacts)),
        );
    if let Some(invite) = &state.invite {
        let busy = invite.task.is_some();
        let mut panel = col().key("teams-guest-panel").w_full().gap(6.0).radius(6.0).padding(10.0).fill(p.layer1)
            .child(text("Invite a guest to Teams").font(BODY_MED).color(p.text))
            .child(text("This adds the guest to your organization's directory. Rune does not send the invitation email automatically.")
                .key("teams-guest-warning").font(CAPTION).color(p.muted).wrap())
            .child(TextInput::new(&invite.email).width(None).label("Guest email address").placeholder("guest@example.com")
                .disabled(busy)
                .on_edit_opt(|s: &mut App| Some(&mut s.kernel.slots.get_mut(&TEAMS).contacts.invite.as_mut()?.email))
                .on_submit(|s: &mut App, tx: &mut Tx| start_invite(s, tx))
                .build(&opencode_ui::palette::kit(p)).key("teams-guest-email"));
        if let Some(error) = &invite.error {
            panel = panel.child(text(error.clone()).key("teams-guest-error").font(CAPTION).color(p.danger).wrap());
        }
        if let Some(result) = &invite.result {
            let url = result.redeem_url.clone();
            panel = panel.child(text(format!("Invitation created for {}", result.email)).key("teams-guest-created").font(CAPTION).color(p.info))
                .child(text(result.redeem_url.clone()).key("teams-guest-redeem-url").font(BODY).color(p.text).wrap())
                .child(control(p, "teams-guest-copy", "Copy invite link").on_press(move |s: &mut App, tx: &mut Tx| {
                    harness_log::record("copy", &[("url", &url)]);
                    tx.copy(url.clone());
                    crate::status_toast::succeed(s, "Invite link copied", "");
                    tx.instant();
                }));
        }
        panel = panel.child(row().gap(8.0).center_y()
            .child(control(p, "teams-guest-cancel", "Cancel").on_press(|s: &mut App, tx: &mut Tx| {
                s.kernel.slots.get_mut(&TEAMS).contacts.invite = None;
                tx.instant();
            }))
            .child(control(p, "teams-guest-submit", if busy { "Sending…" } else { "Create invitation" })
                .fill(p.info.alpha(0.2)).on_press(|s: &mut App, tx: &mut Tx| start_invite(s, tx))));
        card = card.child(panel);
    }
    if let Some(share) = &state.share {
        let mut panel = col().key("teams-contact-share-panel").w_full().gap(6.0).radius(6.0).padding(10.0).fill(p.layer1)
            .child(text("Share contact").font(BODY_MED).color(p.text))
            .child(text(share.text()).key("teams-contact-share-preview").font(BODY).color(p.text).wrap());
        let mut toggles = row().gap(6.0).wrap();
        if !share.contact.email.trim().is_empty() {
            toggles = toggles.child(control(p, "teams-share-email", if share.email { "Hide email" } else { "Show email" }).on_press(|s: &mut App, tx: &mut Tx| {
                if let Some(share) = &mut s.kernel.slots.get_mut(&TEAMS).contacts.share {
                    share.email = !share.email;
                }
                tx.instant();
            }));
        }
        if !share.contact.phones.is_empty() {
            toggles = toggles.child(control(p, "teams-share-phone", if share.phone { "Hide phone" } else { "Show phone" }).on_press(|s: &mut App, tx: &mut Tx| {
                if let Some(share) = &mut s.kernel.slots.get_mut(&TEAMS).contacts.share {
                    share.phone = !share.phone;
                }
                tx.instant();
            }));
        }
        if !share.contact.job_title.trim().is_empty() {
            toggles = toggles.child(control(p, "teams-share-title", if share.title { "Hide title" } else { "Show title" }).on_press(|s: &mut App, tx: &mut Tx| {
                if let Some(share) = &mut s.kernel.slots.get_mut(&TEAMS).contacts.share {
                    share.title = !share.title;
                }
                tx.instant();
            }));
        }
        panel = panel.child(toggles).child(row().gap(8.0).center_y()
            .child(control(p, "teams-contact-share-cancel", "Cancel").on_press(|s: &mut App, tx: &mut Tx| {
                s.kernel.slots.get_mut(&TEAMS).contacts.share = None;
                tx.instant();
            }))
            .child(control(p, "teams-contact-share-insert", "Insert into draft").fill(p.info.alpha(0.2)).on_press(|s: &mut App, tx: &mut Tx| {
                let text = s.kernel.slots.get(&TEAMS).contacts.share.as_ref().map(Share::text).unwrap_or_default();
                if s.kernel.slots.get(&TEAMS).contacts.share.is_none() { return; }
                if active_session_id(s).is_none() {
                    crate::status_toast::fail(s, "Open a chat to share a contact.", "");
                    return;
                }
                close_contacts(s, tx);
                s.composer.insert(&text);
                s.composer.focused = true;
                s.composer_on_change(tx);
                tx.instant();
            })));
        card = card.child(panel);
    }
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
                    )
                    .child(control(p, &format!("teams-contact-share-{}", contact.id), "Share").on_press({
                        let contact = contact.clone();
                        move |s: &mut App, tx: &mut Tx| {
                            s.kernel.slots.get_mut(&TEAMS).contacts.share = Some(Share::from_contact(&contact));
                            tx.instant();
                        }
                    })),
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
