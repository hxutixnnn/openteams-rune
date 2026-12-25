use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

use opencode_kernel::AppOverlays;
use opencode_ui::widgets;
use opencode_i18n::t;
use rune::{Cx, El, Tx, col, row, text};
use teams_core::client::{oid_of, profile, search::{self, Filters, PersonCard, Query, Scope}};
use teams_core::domain::Person;

use super::images::{avatar, person_photo_key};
use super::lanes::synthetic_teams_dir;
use super::sidebar::presence_info;
use super::{BODY, BODY_MED, CAPTION, TEAMS};
use crate::App;
use crate::palette::Pal;

pub const PROFILE_CARD_OVERLAY_ID: &str = "dialog.teams_profile_card";

#[derive(Default)]
pub(super) struct State {
    open: bool,
    person: Option<Person>,
    card: Option<PersonCard>,
    task: Option<Receiver<Result<Option<PersonCard>, String>>>,
    error: Option<String>,
    searched: bool,
}

pub(super) fn reset(s: &mut App) {
    let state = std::mem::take(&mut s.kernel.slots.get_mut(&TEAMS).profile_card);
    if state.open { s.on_overlay_closed(PROFILE_CARD_OVERLAY_ID); }
}

pub fn close_profile_card(s: &mut App, tx: &mut Tx) {
    reset(s);
    tx.instant();
}

fn open(s: &mut App, tx: &mut Tx, person: Person) {
    if person.name.trim().is_empty() || oid_of(&person.id).is_none() { return; }
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let Some(session) = slot.session.clone() else { return };
    let state = &mut slot.profile_card;
    let (send, recv) = channel();
    let dir = synthetic_teams_dir();
    let was_open = state.open;
    state.open = true;
    state.person = Some(person.clone());
    state.card = None;
    state.error = None;
    state.searched = false;
    state.task = Some(recv);
    if !was_open { s.on_overlay_opened(PROFILE_CARD_OVERLAY_ID, tx.focused().map(str::to_owned)); }
    std::thread::spawn(move || {
        let target = match oid_of(&person.id) {
            Some(target) => target,
            None => {
                let _ = send.send(Err("Unsupported Teams member.".into()));
                return;
            }
        };
        if let Ok(Some(card)) = profile::fetch_user(&session, &person.id, dir.as_deref()) {
            let _ = send.send(Ok(Some(card)));
            return;
        }
        let result = Query::new(person.name.trim(), &Filters::default(), &session.account_id)
            .and_then(|query| search::search(&session, &query, Scope::People, dir.as_deref()))
            .and_then(|results| {
                Ok(results.cards.into_iter().find(|card| {
                    oid_of(&card.person.id).as_deref() == Some(target.as_str())
                }))
            });
        let _ = send.send(result);
    });
    tx.wake_after(Duration::from_millis(40));
    tx.instant();
}

pub(super) fn avatar_button(s: &App, p: &Pal, person: Option<&str>, name: &str, size: f32) -> El {
    let key = person.and_then(person_photo_key);
    let element = avatar(s, p, key.as_deref(), name, size);
    if name.trim().is_empty() { return element; }
    let Some(id) = person.filter(|id| oid_of(id).is_some()) else { return element };
    if s.kernel.slots.get(&TEAMS).session.is_none() { return element; }
    let person = Person { id: id.to_owned(), name: name.to_owned() };
    element.role("button").help(t!("rune.teams.viewProfile", name = name))
        .on_press(move |s: &mut App, tx: &mut Tx| open(s, tx, person.clone()))
}

pub(super) fn poll(s: &mut App, tx: &mut Tx) -> bool {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let state = &mut slot.profile_card;
    let result = {
        let Some(task) = &state.task else { return false };
        task.try_recv()
    };
    match result {
        Err(TryRecvError::Empty) => {
            tx.wake_after(Duration::from_millis(40));
            false
        }
        result => {
            state.task = None;
            state.searched = true;
            match result.unwrap_or_else(|_| Err("Profile lookup interrupted.".into())) {
                Ok(card) => state.card = card,
                Err(error) => state.error = Some(error),
            }
            true
        }
    }
}

fn detail(p: &Pal, key: &'static str, label: &'static str, value: &str) -> Option<El> {
    let value = value.trim();
    (!value.is_empty()).then(|| row().w_full().center_y().gap(8.0)
        .child(text(label.to_owned()).font(CAPTION).color(p.muted).w(88.0))
        .child(text(value.to_owned()).key(key).font(BODY).color(p.text).grow(1.0).shrink().wrap()))
}

fn control(p: &Pal, key: &str, label: &str) -> El {
    row().key(key.to_owned()).role("button").label(label.to_owned()).center().h(28.0)
        .radius(6.0).px(9.0).fill(p.layer1).hover(p.hover)
        .child(text(label.to_owned()).font(CAPTION).color(p.text))
}

pub fn profile_card_dialog(s: &App, p: &Pal, cx: &Cx<App>) -> Vec<El> {
    let state = &s.kernel.slots.get(&TEAMS).profile_card;
    if !state.open { return Vec::new(); }
    let Some(person) = &state.person else { return Vec::new() };
    let display_name = state.card.as_ref().map(|card| card.person.name.as_str())
        .filter(|name| !name.trim().is_empty()).unwrap_or(person.name.as_str());
    let presence = super::own_status::presence(s, &person.id);
    let availability = presence.and_then(|value| presence_info(p, &value.availability));
    let mut dialog = widgets::dialog_card(p, widgets::DialogKind::Form)
        .key("teams-profile-card").label(t!("rune.teams.profileCard")).modal_tx(true, close_profile_card).padding(18.0).gap(12.0)
        .child(row().w_full().center_y().gap(12.0)
            .child(avatar(s, p, person_photo_key(&person.id).as_deref(), display_name, 48.0))
            .child(col().grow(1.0).shrink().min_w(0.0).gap(3.0)
                .child(text(display_name.to_string()).key("teams-profile-card-name").font(BODY_MED).color(p.text).truncate())
                .children(availability.map(|(label, color)| {
                    text(label.to_owned()).key("teams-profile-card-presence").font(CAPTION).color(color)
                })))
            .child(control(p, "teams-profile-card-close", t!("common.close")).on_press(close_profile_card)));
    let watched = super::watch::is_watched(s, &person.id);
    let watch_label = if watched { t!("rune.teams.cancelNotify") } else { t!("rune.teams.notifyWhenAvailable") };
    let watch_id = person.id.clone();
    let watch_name = person.name.clone();
    dialog = dialog.child(control(p, "teams-profile-watch", watch_label)
        .on_press(move |s: &mut App, tx: &mut Tx| super::watch::toggle(s, tx, &watch_id, &watch_name)));
    let priority = super::priority::is_priority(s, &person.id);
    let priority_label = if priority { t!("rune.teams.removePriority") } else { t!("rune.teams.makePriority") };
    let priority_id = person.id.clone();
    let priority_name = person.name.clone();
    dialog = dialog.child(control(p, "teams-profile-priority", priority_label)
        .on_press(move |s: &mut App, tx: &mut Tx| super::priority::toggle(s, tx, &priority_id, &priority_name)));
    let blocked = super::block_contacts::is_blocked(s, &person.id);
    let block_label = if blocked { t!("rune.teams.unblockContact") } else { t!("rune.teams.blockContact") };
    let block_id = person.id.clone();
    let block_name = person.name.clone();
    dialog = dialog.child(control(p, "teams-profile-block", block_label)
        .on_press(move |s: &mut App, tx: &mut Tx| super::block_contacts::toggle(s, tx, &block_id, &block_name)));
    if let Some(value) = presence {
        for (key, label, content) in [
            ("teams-profile-card-note", t!("rune.teams.statusLabel"), value.note()),
            ("teams-profile-card-office", t!("rune.teams.outOfOffice"), value.out_of_office.as_str()),
        ] {
            if let Some(row) = detail(p, key, label, content) { dialog = dialog.child(row); }
        }
    }
    if let Some(card) = &state.card {
        for (key, label, value) in [
            ("teams-profile-card-title", t!("rune.teams.titleLabel"), card.job_title.as_str()),
            ("teams-profile-card-department", t!("rune.teams.department"), card.department.as_str()),
            ("teams-profile-card-company", t!("rune.teams.company"), card.company.as_str()),
            ("teams-profile-card-location", t!("rune.teams.office"), card.office.as_str()),
            ("teams-profile-card-email", t!("rune.teams.email"), card.email.as_str()),
        ] {
            if let Some(row) = detail(p, key, label, value) { dialog = dialog.child(row); }
        }
        if let Some(row) = detail(p, "teams-profile-card-phones", t!("rune.teams.phones"), &card.phones.join(", ")) {
            dialog = dialog.child(row);
        }
    }
    if state.task.is_some() {
        dialog = dialog.child(text(t!("rune.teams.loadingProfile")).key("teams-profile-card-loading").font(BODY).color(p.muted));
    }
    if let Some(error) = &state.error {
        dialog = dialog.child(text(error.clone()).key("teams-profile-card-error").font(BODY).color(p.danger).wrap());
    } else if state.searched && state.card.is_none() {
        dialog = dialog.child(text(t!("rune.teams.noProfileDetails")).key("teams-profile-card-empty").font(BODY).color(p.muted));
    }
    widgets::sized_modal("teams-profile-card-view", p, widgets::DialogSize::Normal, widgets::Fit::Anchored,
        widgets::dialog_window(cx, s.effective_zoom()), dialog)
}
