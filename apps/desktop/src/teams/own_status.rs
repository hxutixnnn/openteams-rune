use std::collections::HashMap;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use opencode_kernel::AppOverlays;
use opencode_ui::widgets;
use opencode_i18n::t;
use rune::{Cx, El, TextEdit, Tx, col, el, row, text};
use rune_kit::TextInput;
use teams_core::client::{arrival_ms, now_ms, oid_of, status::{Client, Expiry, Office, Presence, Request, Response, local_input}, work_location::{self, WorkLocation, WorkLocationState}};

use super::{BODY, BODY_MED, CAPTION, TEAMS, lanes::synthetic_teams_dir, sidebar::presence_info};
use crate::App;
use crate::palette::Pal;

pub const STATUS_OVERLAY_ID: &str = "dialog.teams_status";
const OPTIONS: [(&str, opencode_i18n::Key); 6] = [
    ("Available", opencode_i18n::key!("rune.teams.presenceAvailable")), ("Busy", opencode_i18n::key!("rune.teams.presenceBusy")), ("DoNotDisturb", opencode_i18n::key!("rune.teams.presenceDnd")),
    ("BeRightBack", opencode_i18n::key!("rune.teams.presenceBrb")), ("Away", opencode_i18n::key!("rune.teams.presenceAppearAway")), ("Offline", opencode_i18n::key!("rune.teams.presenceAppearOffline")),
];

#[derive(Clone, Copy, Default, PartialEq)]
enum Page { #[default] Availability, Message, Office }

#[derive(Default)]
struct Draft {
    page: Page,
    choice: String,
    duration: Expiry,
    custom: TextEdit,
    message: TextEdit,
    pinned: bool,
    clear: Expiry,
    clear_at: TextEdit,
    reply: TextEdit,
    start: TextEdit,
    end: TextEdit,
    office: Option<Office>,
}

impl Draft {
    fn with_presence(p: &Presence) -> Self {
        let mut draft = Self {
            choice: p.availability.clone(), pinned: p.pinned, clear: Expiry::Today, ..Self::default()
        };
        draft.message.replace_text(p.note());
        if !p.note().is_empty() {
            draft.clear = Expiry::Default;
            if let Some(expiry) = p.expiry.filter(|ms| *ms < 253_370_764_800_000) {
                draft.clear = Expiry::Custom;
                draft.clear_at.replace_text(&local_input(expiry as i64));
            }
        }
        draft
    }

    fn load_office(&mut self, office: Office) {
        let local = |value: &Option<String>| value.as_deref().and_then(arrival_ms)
            .map(|ms| local_input(ms as i64)).unwrap_or_default();
        self.reply.replace_text(&office.internal_reply_message);
        self.start.replace_text(&local(&office.scheduled_start_date_time));
        self.end.replace_text(&local(&office.scheduled_end_date_time));
        self.office = Some(office);
    }

    fn action(&self, reset: bool) -> Result<Request, String> {
        match self.page {
            Page::Availability if reset => Ok(Request::Reset),
            Page::Availability => Ok(Request::Set {
                availability: self.choice.clone(), until: self.duration.resolve(&self.custom.text)?,
            }),
            Page::Message => {
                let message = if reset { String::new() } else { self.message.text.trim().to_owned() };
                let expiry = if message.is_empty() { None } else { self.clear.resolve(&self.clear_at.text)? };
                Ok(Request::Note { message, pinned: self.pinned, expiry })
            }
            Page::Office => {
                let mut office = self.office.clone().ok_or("Load your current automatic replies first.")?;
                if reset {
                    office.status = "disabled".into();
                    office.scheduled_start_date_time = None;
                    office.scheduled_end_date_time = None;
                } else {
                    office.schedule(&self.reply.text, &self.start.text, &self.end.text)?;
                }
                Ok(Request::SetOffice(office))
            }
        }
    }
}

struct Pending {
    success: Option<&'static str>,
    rx: Receiver<(Client, Result<Response, String>)>,
}

#[derive(Default)]
pub(super) struct State {
    people: HashMap<String, Presence>,
    me: Presence,
    client: Client,
    next: Option<Instant>,
    task: Option<Pending>,
    draft: Option<Draft>,
    error: Option<String>,
    office: Option<Office>,
    location: Option<WorkLocationState>,
    location_loaded: bool,
    location_task: Option<Receiver<Result<Option<WorkLocationState>, String>>>,
    location_write: Option<Receiver<Result<Option<WorkLocationState>, String>>>,
    location_error: Option<String>,
}

pub(super) fn reset(s: &mut App) {
    let old = std::mem::take(&mut s.kernel.slots.get_mut(&TEAMS).status);
    if old.draft.is_some() { s.on_overlay_closed(STATUS_OVERLAY_ID); }
}

pub(super) fn set_availability(s: &mut App, tx: &mut Tx, availability: &str) {
    start(s, tx, Request::Set { availability: availability.to_string(), until: None });
}

fn start_location(s: &mut App, tx: &mut Tx, kind: Option<WorkLocation>) {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let Some(session) = slot.session.clone() else { return };
    if slot.status.location_write.is_some() { return; }
    let dir = synthetic_teams_dir();
    let (sender, rx) = channel();
    slot.status.location_write = Some(rx);
    slot.status.location_error = None;
    std::thread::spawn(move || {
        let result = match kind {
            Some(kind) => work_location::set(&session, kind, dir.as_deref())
                .map(|()| Some(WorkLocationState { kind: Some(kind), source: "manual".to_string() })),
            None => work_location::clear(&session, dir.as_deref())
                .map(|()| Some(WorkLocationState { kind: None, source: "manual".to_string() })),
        };
        let _ = sender.send(result);
    });
    tx.wake_after(Duration::from_millis(40));
    tx.instant();
}

fn start(s: &mut App, tx: &mut Tx, action: Request) {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let Some(session) = slot.session.clone() else { return };
    let state = &mut slot.status;
    if state.task.is_some() { return; }
    let success = match &action {
        Request::Read | Request::GetOffice => None,
        Request::Set { .. } => Some("Status updated"),
        Request::Reset => Some("Status reset"),
        Request::Note { message, .. } if message.is_empty() => Some("Status message cleared"),
        Request::Note { .. } => Some("Status message updated"),
        Request::SetOffice(o) if o.status == "disabled" => Some("Automatic replies turned off"),
        Request::SetOffice(_) => Some("Out of office scheduled"),
    };
    let mut client = std::mem::take(&mut state.client);
    let cache = slot.cache.clone();
    let dir = synthetic_teams_dir();
    let endpoint = slot.realtime.endpoint();
    let (sender, rx) = channel();
    state.task = Some(Pending { success, rx });
    state.error = None;
    std::thread::spawn(move || {
        let mut peers = Vec::new();
        if !matches!(action, Request::GetOffice | Request::SetOffice(_)) && let Some(cache) = cache {
            for chat in cache.load_chats().into_iter().filter(|c| c.id.ends_with("@unq.gbl.spaces")) {
                for member in chat.members {
                    let Some(oid) = oid_of(&member.id) else { continue };
                    if oid.eq_ignore_ascii_case(&session.account_id) { continue; }
                    let mri = format!("8:orgid:{oid}");
                    if !peers.contains(&mri) { peers.push(mri); }
                }
                if peers.len() >= 649 { break; }
            }
        }
        let result = client.execute(&session, dir.as_deref(), endpoint.as_deref(), &peers, action);
        let _ = sender.send((client, result));
    });
    tx.wake_after(Duration::from_millis(40));
}

pub(super) fn poll(s: &mut App, tx: &mut Tx) -> bool {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let Some(session) = &slot.session else { return false };
    let session = session.clone();
    let state = &mut slot.status;
    let mut location_changed = false;
    let mut location_toast = false;
    if let Some(rx) = &state.location_task {
        match rx.try_recv() {
            Err(TryRecvError::Empty) => tx.wake_after(Duration::from_millis(40)),
            Ok(result) => {
                state.location_task = None;
                state.location_loaded = true;
                match result {
                    Ok(Some(value)) => {
                        state.location = Some(value);
                        state.location_error = None;
                    }
                    Ok(None) => state.location = None,
                    Err(error) => state.location_error = Some(error),
                }
                location_changed = true;
            }
            Err(_) => {
                state.location_task = None;
                state.location_loaded = true;
                state.location_error = Some("Work location interrupted.".into());
                location_changed = true;
            }
        }
    }
    if let Some(rx) = &state.location_write {
        match rx.try_recv() {
            Err(TryRecvError::Empty) => tx.wake_after(Duration::from_millis(40)),
            Ok(result) => {
                state.location_write = None;
                match result {
                    Ok(value) => {
                        state.location = value;
                        state.location_error = None;
                        location_toast = true;
                    }
                    Err(error) => state.location_error = Some(error),
                }
                location_changed = true;
            }
            Err(_) => {
                state.location_write = None;
                state.location_error = Some("Work location interrupted.".into());
                location_changed = true;
            }
        }
    }
    if state.draft.is_some() && !state.location_loaded && state.location_task.is_none()
        && state.location_write.is_none() && state.task.is_none() {
        if synthetic_teams_dir().is_some_and(|dir| !dir.join("graph-presence.json").exists()) {
            state.location_loaded = true;
        } else {
            let dir = synthetic_teams_dir();
            let fetch_session = session.clone();
            let (sender, rx) = channel();
            state.location_task = Some(rx);
            state.location_error = None;
            std::thread::spawn(move || {
                let _ = sender.send(work_location::fetch(&fetch_session, dir.as_deref()));
            });
            tx.wake_after(Duration::from_millis(40));
        }
    }
    if location_changed {
        slot.unread_version = slot.unread_version.wrapping_add(1);
        tx.instant();
        if location_toast {
            crate::status_toast::succeed(s, "Work location updated", "");
        }
        return true;
    }
    let state = &mut slot.status;
    let Some(task) = &state.task else {
        if state.draft.is_some() || state.next.is_some_and(|when| when > Instant::now()) { return false; }
        state.next = Some(Instant::now() + Duration::from_secs(120));
        if synthetic_teams_dir().is_some_and(|dir| !dir.join("presence-routes.json").exists()) { return false; }
        start(s, tx, Request::Read);
        return false;
    };
    let result = match task.rx.try_recv() {
        Err(TryRecvError::Empty) => {
            tx.wake_after(Duration::from_millis(40));
            return false;
        }
        Err(TryRecvError::Disconnected) => Err("Status update interrupted.".into()),
        Ok((client, result)) => {
            state.client = client;
            result
        }
    };
    let success = task.success;
    state.task = None;
    match result {
        Ok(Response::People(mut people)) => {
            state.me = people.remove(&format!("8:orgid:{}", session.account_id)).unwrap_or_default();
            state.people = people;
            let now = now_ms() as u64;
            let delay = state.people.values().chain([&state.me])
                .flat_map(|p| [p.until, p.expiry]).flatten().filter(|ms| *ms > now)
                .map(|ms| ms - now).min().unwrap_or(120_000).clamp(1000, 120_000);
            state.next = Some(Instant::now() + Duration::from_millis(delay));
            tx.wake_after(Duration::from_millis(delay));
            if state.draft.is_some() { state.draft = Some(Draft::with_presence(&state.me)); }
        }
        Ok(Response::Office(office)) => {
            if let Some(draft) = &mut state.draft { draft.load_office(office.clone()); }
            state.office = Some(office);
        }
        Err(error) => {
            state.error = Some(error);
            return true;
        }
    }
    slot.unread_version = slot.unread_version.wrapping_add(1);
    if let Some(label) = success {
        close_status(s, tx);
        crate::status_toast::succeed(s, label, "");
    }
    true
}

pub(super) fn is_dnd(s: &App) -> bool {
    s.kernel.slots.get(&TEAMS).status.me.availability == "DoNotDisturb"
}

pub(super) fn presence<'a>(s: &'a App, person_id: &str) -> Option<&'a Presence> {
    let slot = s.kernel.slots.get(&TEAMS);
    let oid = oid_of(person_id)?;
    if slot.session.as_ref().is_some_and(|session| session.account_id.eq_ignore_ascii_case(&oid)) {
        Some(&slot.status.me)
    } else {
        slot.status.people.get(&format!("8:orgid:{oid}"))
    }
}

pub(super) fn peer<'a>(s: &'a App, sid: &str) -> Option<&'a Presence> {
    let slot = s.kernel.slots.get(&TEAMS);
    if slot.status.people.is_empty() || !slot.chat_by_session.get(sid)?.ends_with("@unq.gbl.spaces") { return None; }
    s.fixture_run.fixture["teams"]["chats"][sid]["roster"].as_array()?.iter()
        .filter_map(|p| oid_of(p["id"].as_str()?))
        .find_map(|oid| slot.status.people.get(&format!("8:orgid:{oid}")))
}

pub fn status_banner(s: &App, p: &Pal, sid: &str) -> Option<El> {
    let who = peer(s, sid)?;
    let value = if who.pinned && !who.note().is_empty() { who.note().to_owned() }
        else if !who.out_of_office.is_empty() { format!("Out of office · {}", who.out_of_office) }
        else { return None };
    Some(row().key("teams-status-banner").w_full().px(14.0).py(7.0).fill(p.layer1).center_y().gap(8.0)
        .child(el().w(3.0).h(14.0).radius(2.0).fill(p.info))
        .child(text(value).key("teams-status-banner-text").font(BODY).color(p.text).truncate().shrink()))
}

fn identity(s: &App, p: &Pal) -> El {
    let slot = s.kernel.slots.get(&TEAMS);
    let me = &slot.status.me;
    let (label, color) = presence_info(p, &me.availability).unwrap_or((t!("rune.teams.setStatus"), p.muted));
    let mut detail = col().grow(1.0).shrink().min_w(0.0).gap(3.0)
        .child(text(super::account_label(s).unwrap_or_default()).font(BODY_MED).color(p.text).truncate())
        .child(row().center_y().gap(5.0)
            .child(el().size(8.0, 8.0).radius(4.0).fill(color))
            .child(text(label).key("teams-own-availability").font(CAPTION).color(p.muted)));
    if !me.note().is_empty() {
        detail = detail.child(text(me.note().to_owned()).key("teams-own-message").font(CAPTION).color(p.text).truncate());
    }
    let scheduled = slot.status.office.as_ref().is_some_and(|o| o.status == "scheduled"
        && o.scheduled_end_date_time.as_deref().and_then(arrival_ms).is_some_and(|ms| ms > now_ms() as u64));
    if !me.out_of_office.is_empty() || scheduled {
        let label = if me.out_of_office.is_empty() { t!("rune.teams.outOfOfficeScheduled") } else { t!("rune.teams.outOfOffice") };
        detail = detail.child(text(label).key("teams-own-office").font(CAPTION).color(p.info).truncate());
    }
    detail
}

pub fn profile_button(s: &App, p: &Pal) -> Option<El> {
    let slot = s.kernel.slots.get(&TEAMS);
    slot.session.as_ref()?;
    Some(row().key("teams-profile").role("button").label(t!("rune.teams.profileAndStatus")).w_full()
        .center_y().px(12.0).py(7.0).radius(6.0).hover(p.hover)
        .child(identity(s, p)).child(text("•••").font(CAPTION).color(p.muted))
        .on_press(|s: &mut App, tx: &mut Tx| {
            let state = &mut s.kernel.slots.get_mut(&TEAMS).status;
            state.draft = Some(Draft::with_presence(&state.me));
            state.location_loaded = false;
            state.location = None;
            state.location_error = None;
            s.on_overlay_opened(STATUS_OVERLAY_ID, tx.focused().map(str::to_owned));
            tx.instant();
        }))
}

pub fn close_status(s: &mut App, tx: &mut Tx) {
    let state = &mut s.kernel.slots.get_mut(&TEAMS).status;
    if state.task.as_ref().is_some_and(|task| task.success.is_some()) { return; }
    state.draft = None;
    state.error = None;
    s.on_overlay_closed(STATUS_OVERLAY_ID);
    tx.instant();
}

fn choose_page(s: &mut App, tx: &mut Tx, page: Page) {
    let state = &mut s.kernel.slots.get_mut(&TEAMS).status;
    if state.task.is_some() { return; }
    let Some(draft) = &mut state.draft else { return };
    draft.page = page;
    state.error = None;
    if page == Page::Office && draft.office.is_none() {
        start(s, tx, Request::GetOffice);
    }
    tx.instant();
}

fn save(s: &mut App, tx: &mut Tx, reset: bool) {
    let state = &mut s.kernel.slots.get_mut(&TEAMS).status;
    let Some(draft) = &state.draft else { return };
    if state.task.is_some() { return; }
    match draft.action(reset) {
        Ok(action) => start(s, tx, action),
        Err(error) => state.error = Some(error),
    }
    tx.instant();
}

fn button(p: &Pal, key: &str, label: &str, selected: bool) -> El {
    row().key(key.to_owned()).role("button").label(label.to_owned()).center().h(30.0).radius(6.0)
        .px(9.0).fill(if selected { p.info.alpha(0.18) } else { p.layer1 }).hover(p.hover)
        .child(text(label.to_owned()).font(CAPTION).color(if selected { p.info } else { p.text }))
}

fn edit(p: &Pal, draft: &Draft, disabled: bool, key: &'static str, label: &'static str,
    get: fn(&Draft) -> &TextEdit, set: fn(&mut Draft) -> &mut TextEdit) -> El {
    TextInput::new(get(draft)).width(None).large().label(label).placeholder(label).disabled(disabled)
        .on_edit_opt(move |s: &mut App| Some(set(s.kernel.slots.get_mut(&TEAMS).status.draft.as_mut()?)))
        .build(&opencode_ui::palette::kit(p)).key(key)
}

fn expiry_choices(p: &Pal, draft: &Draft, busy: bool) -> El {
    let note = draft.page == Page::Message;
    let selected = if note { draft.clear } else { draft.duration };
    let mut options = vec![(Expiry::Default, "default", if note { t!("rune.teams.never") } else { t!("common.default") })];
    if !note { options.push((Expiry::HalfHour, "half", t!("rune.teams.durationHalfHour"))); }
    options.push((Expiry::OneHour, "one", t!("rune.teams.durationOneHour")));
    options.push(if note { (Expiry::FourHours, "four", t!("rune.teams.durationFourHours")) } else { (Expiry::TwoHours, "two", t!("rune.teams.durationTwoHours")) });
    options.extend([(Expiry::Today, "today", t!("sidebar.recent.group.date.today")), (Expiry::ThisWeek, "week", t!("rune.teams.thisWeek")), (Expiry::Custom, "custom", t!("rune.teams.custom"))]);
    let mut body = col().w_full().gap(6.0).child(text(if note { t!("rune.teams.clearStatusAfter") } else { t!("rune.teams.duration") })
        .font(BODY_MED).color(p.text));
    for chunk in options.chunks(4) {
        let mut line = row().w_full().gap(6.0);
        for &(expiry, key, label) in chunk {
            line = line.child(button(p, &format!("teams-status-time-{key}"), label, selected == expiry).grow(1.0)
                .on_press(move |s: &mut App, tx: &mut Tx| {
                    if busy { return; }
                    if let Some(draft) = &mut s.kernel.slots.get_mut(&TEAMS).status.draft {
                        if note { draft.clear = expiry; } else { draft.duration = expiry; }
                        tx.instant();
                    }
                }));
        }
        body = body.child(line);
    }
    if selected == Expiry::Custom {
        let label = t!("rune.teams.untilLocal");
        body = body.child(if note {
            edit(p, draft, busy, "teams-status-custom", label, |d| &d.clear_at, |d| &mut d.clear_at)
        } else {
            edit(p, draft, busy, "teams-status-custom", label, |d| &d.custom, |d| &mut d.custom)
        });
    }
    body
}

pub fn status_dialog(s: &App, p: &Pal, cx: &Cx<App>) -> Vec<El> {
    let state = &s.kernel.slots.get(&TEAMS).status;
    let Some(draft) = &state.draft else { return Vec::new() };
    let busy = state.task.is_some();
    let mut tabs = row().w_full().gap(6.0);
    for (page, key, label) in [(Page::Availability, "availability", t!("rune.teams.availability")), (Page::Message, "message", t!("rune.teams.statusMessage")),
        (Page::Office, "office", t!("rune.teams.outOfOffice"))] {
        tabs = tabs.child(button(p, &format!("teams-status-{key}"), label, page == draft.page).grow(1.0)
            .on_press(move |s: &mut App, tx: &mut Tx| choose_page(s, tx, page)));
    }
    let mut card = widgets::dialog_card(p, widgets::DialogKind::Form).key("teams-status-dialog").label(t!("rune.teams.yourProfile"))
        .modal_tx(true, close_status).padding(18.0).gap(12.0)
        .child(row().w_full().center_y().gap(10.0)
            .child(text(t!("rune.teams.yourStatus")).font(BODY_MED).color(p.text).grow(1.0))
            .child(button(p, "teams-status-close", t!("common.close"), false).on_press(close_status)))
        .child(tabs)
        .child(super::profile_photo::row_control(s, p));
    let (submit, reset) = match draft.page {
        Page::Availability => {
            if state.me.forced && let Some(until) = state.me.until {
                card = card.child(text(t!("rune.teams.overrideEnds", time = local_input(until as i64))).font(CAPTION).color(p.muted));
            }
            for chunk in OPTIONS.chunks(3) {
                let mut line = row().w_full().gap(6.0);
                for &(value, label) in chunk {
                    let label = opencode_i18n::I18N.text(label);
                    line = line.child(button(p, &format!("teams-status-set-{value}"), label, draft.choice == value).grow(1.0)
                        .on_press(move |s: &mut App, tx: &mut Tx| {
                            if !busy && let Some(draft) = &mut s.kernel.slots.get_mut(&TEAMS).status.draft {
                                draft.choice = value.to_owned();
                                tx.instant();
                            }
                        }));
                }
                card = card.child(line);
            }
            card = card.child(expiry_choices(p, draft, busy));
            let current = state.location.as_ref().and_then(|location| location.kind);
            let location_label = match state.location.as_ref().and_then(|location| location.kind) {
                None => t!("rune.teams.automatic"),
                Some(WorkLocation::Office) => t!("rune.teams.office"),
                Some(WorkLocation::Remote) => t!("rune.teams.remote"),
                Some(WorkLocation::TimeOff) => t!("rune.teams.timeOff"),
            };
            let mut location_row = row().w_full().gap(6.0).wrap()
                .child(button(p, "teams-status-location-office", t!("rune.teams.office"), current == Some(WorkLocation::Office))
                    .on_press(|s: &mut App, tx: &mut Tx| start_location(s, tx, Some(WorkLocation::Office))))
                .child(button(p, "teams-status-location-remote", t!("rune.teams.remote"), current == Some(WorkLocation::Remote))
                    .on_press(|s: &mut App, tx: &mut Tx| start_location(s, tx, Some(WorkLocation::Remote))))
                .child(button(p, "teams-status-location-timeoff", t!("rune.teams.timeOff"), current == Some(WorkLocation::TimeOff))
                    .on_press(|s: &mut App, tx: &mut Tx| start_location(s, tx, Some(WorkLocation::TimeOff))))
                .child(button(p, "teams-status-location-clear", t!("common.clear"), current.is_none())
                    .on_press(|s: &mut App, tx: &mut Tx| start_location(s, tx, None)));
            card = card.child(col().key("teams-work-location-section").w_full().gap(6.0).pt(6.0)
                .child(text(t!("rune.teams.workLocation")).font(BODY_MED).color(p.text))
                .child(text(location_label).key("teams-work-location").font(CAPTION).color(p.muted))
                .child(location_row));
            if let Some(error) = &state.location_error {
                card = card.child(text(error.clone()).key("teams-work-location-error").font(CAPTION).color(p.danger).wrap());
            }
            (t!("rune.teams.setStatus"), t!("rune.teams.resetStatus"))
        }
        Page::Message => {
            card = card.child(edit(p, draft, busy, "teams-status-text", t!("rune.teams.setStatusMessage"), |d| &d.message, |d| &mut d.message))
                .child(button(p, "teams-status-pin", if draft.pinned { t!("rune.teams.showWhenMessageMeOn") } else { t!("rune.teams.showWhenMessageMe") }, draft.pinned)
                    .on_press(move |s: &mut App, tx: &mut Tx| {
                        if !busy && let Some(draft) = &mut s.kernel.slots.get_mut(&TEAMS).status.draft {
                            draft.pinned = !draft.pinned;
                            tx.instant();
                        }
                    }))
                .child(expiry_choices(p, draft, busy));
            (t!("rune.teams.saveMessageAction"), t!("rune.teams.clearMessage"))
        }
        Page::Office => {
            if let Some(current) = &draft.office {
                let label = match current.status.as_str() {
                    "scheduled" => t!("rune.teams.autoRepliesScheduled"),
                    "alwaysEnabled" => t!("rune.teams.autoRepliesOn"),
                    _ => t!("rune.teams.autoRepliesOff"),
                };
                card = card.child(text(label).font(BODY_MED).color(p.text))
                    .child(edit(p, draft, busy, "teams-status-reply", t!("rune.teams.outOfOfficeMessage"), |d| &d.reply, |d| &mut d.reply))
                    .child(text(t!("rune.teams.localTimeFormat")).font(CAPTION).color(p.muted))
                    .child(edit(p, draft, busy, "teams-status-start", t!("rune.teams.startLabel"), |d| &d.start, |d| &mut d.start))
                    .child(edit(p, draft, busy, "teams-status-end", t!("rune.teams.endLabel"), |d| &d.end, |d| &mut d.end));
                if current.external_audience != "none" {
                    card = card.child(text(t!("rune.teams.externalAutoReply")).font(CAPTION).color(p.muted).wrap());
                }
            }
            (t!("rune.teams.schedule"), t!("rune.teams.turnOff"))
        }
    };
    if let Some(error) = &state.error {
        card = card.child(text(error.clone()).key("teams-status-error").font(BODY).color(p.danger).wrap());
    }
    if busy {
        card = card.child(text(t!("rune.teams.updating")).font(BODY).color(p.muted));
    } else if draft.page == Page::Office && draft.office.is_none() {
        card = card.child(button(p, "teams-status-retry", t!("rune.teams.retry"), false)
            .on_press(|s: &mut App, tx: &mut Tx| choose_page(s, tx, Page::Office)));
    } else {
        card = card.child(row().w_full().gap(10.0)
            .child(button(p, "teams-status-reset", reset, false).on_press(|s: &mut App, tx: &mut Tx| save(s, tx, true)))
            .child(el().grow(1.0))
            .child(button(p, "teams-status-submit", submit, true).on_press(|s: &mut App, tx: &mut Tx| save(s, tx, false))));
    }
    widgets::sized_modal("teams-profile-view", p, widgets::DialogSize::Large, widgets::Fit::Anchored,
        widgets::dialog_window(cx, s.effective_zoom()), card)
}
