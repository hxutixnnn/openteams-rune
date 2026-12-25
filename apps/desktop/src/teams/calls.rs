use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

use opencode_kernel::AppOverlays;
use opencode_ui::widgets;
use opencode_i18n::t;
use rune::{Cx, El, TextEdit, Tx, col, row, text};
use rune_kit::{ScrollBar, TextInput};

use teams_core::client::links::phone_uri;
use teams_core::client::meetings::{Meeting, create_meeting};

use super::util::{message_id_for, session_id_for};
use super::lanes::synthetic_teams_dir;
use super::{BODY, BODY_MED, CAPTION, TEAMS};
use crate::App;
use crate::palette::Pal;

pub const CALLS_OVERLAY_ID: &str = "dialog.teams_calls";

#[derive(Default)]
pub(super) struct State {
    open: bool,
    missed_only: bool,
    number: TextEdit,
    error: Option<String>,
    review: Option<String>,
    meeting: Option<Meeting>,
    meeting_task: Option<Receiver<Result<Meeting, String>>>,
    meeting_error: Option<String>,
}

struct CallEntry {
    mid: String,
    sid: String,
    title: String,
    sender: String,
    label: String,
    missed: bool,
}

pub(super) fn reset(s: &mut App) {
    let state = &mut s.kernel.slots.get_mut(&TEAMS).calls;
    state.meeting_task = None;
    if std::mem::take(&mut state.open) {
        s.on_overlay_closed(CALLS_OVERLAY_ID);
    }
}

pub fn close_calls(s: &mut App, tx: &mut Tx) {
    s.kernel.slots.get_mut(&TEAMS).calls.open = false;
    s.on_overlay_closed(CALLS_OVERLAY_ID);
    tx.instant();
}

fn control(p: &Pal, key: &str, label: &str) -> El {
    row().key(key.to_owned()).role("button").label(label.to_owned()).center().h(26.0)
        .radius(6.0).px(9.0).fill(p.layer1).hover(p.hover)
        .child(text(label.to_owned()).font(CAPTION).color(p.text))
}

pub(super) fn button(s: &App, p: &Pal) -> Option<El> {
    s.kernel.slots.get(&TEAMS).session.as_ref()?;
    Some(control(p, "teams-calls", t!("rune.teams.calls")).on_press(|s: &mut App, tx: &mut Tx| {
        s.kernel.slots.get_mut(&TEAMS).calls.open = true;
        s.on_overlay_opened(CALLS_OVERLAY_ID, tx.focused().map(str::to_owned));
        tx.instant();
    }))
}

fn entries(s: &App) -> Vec<CallEntry> {
    let slot = s.kernel.slots.get(&TEAMS);
    let Some(cache) = &slot.cache else { return Vec::new() };
    let mut out = Vec::new();
    for chat in cache.load_chats() {
        let sid = session_id_for(&chat.id);
        let Some(info) = s.sessions.iter().find(|info| info.id.as_str() == sid) else { continue };
        for message in cache.load_messages(&chat.id) {
            let Some(label) = teams_core::html::call_label(&message.html) else { continue };
            let mid = message_id_for(&chat.id, &message.id);
            out.push((CallEntry {
                mid,
                sid: sid.clone(),
                title: info.title.to_string(),
                sender: if message.sender_name.is_empty() { t!("rune.teams.unknown").to_string() } else { message.sender_name.clone() },
                missed: label.starts_with("Missed call"),
                label,
            }, teams_core::client::arrival_ms(&message.arrival).unwrap_or(0)));
        }
    }
    out.sort_by(|a, b| b.1.cmp(&a.1));
    out.into_iter().take(50).map(|(entry, _)| entry).collect()
}

fn review_number(s: &mut App) {
    let state = &mut s.kernel.slots.get_mut(&TEAMS).calls;
    match phone_uri(&state.number.text) {
        Ok(uri) => {
            state.error = None;
            state.review = Some(uri);
        }
        Err(error) => {
            state.error = Some(error.to_string());
            state.review = None;
        }
    }
}

fn confirm_call(s: &mut App, tx: &mut Tx) {
    let uri = {
        let state = &mut s.kernel.slots.get_mut(&TEAMS).calls;
        let Some(uri) = state.review.take() else { return };
        state.error = None;
        uri
    };
    harness_log::open_url(tx, &uri);
    tx.instant();
}

fn confirm_sms(s: &mut App, tx: &mut Tx) {
    let uri = {
        let state = &mut s.kernel.slots.get_mut(&TEAMS).calls;
        let Some(uri) = state.review.take() else { return };
        state.error = None;
        uri.replacen("tel:", "sms:", 1)
    };
    harness_log::open_url(tx, &uri);
    tx.instant();
}

fn cancel_review(s: &mut App, tx: &mut Tx) {
    s.kernel.slots.get_mut(&TEAMS).calls.review = None;
    tx.instant();
}

fn start_meeting(s: &mut App, tx: &mut Tx) {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let Some(session) = slot.session.clone() else { return };
    if slot.calls.meeting_task.is_some() {
        return;
    }
    let (send, recv) = channel();
    let dir = synthetic_teams_dir();
    slot.calls.meeting_task = Some(recv);
    slot.calls.meeting = None;
    slot.calls.meeting_error = None;
    std::thread::spawn(move || {
        let _ = send.send(create_meeting(&session, "Meet now", teams_core::client::now_ms().max(0) as u64, 60, dir.as_deref()));
    });
    tx.wake_after(Duration::from_millis(40));
    tx.instant();
}

pub(super) fn poll(s: &mut App, tx: &mut Tx) -> bool {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let result = {
        let Some(rx) = &slot.calls.meeting_task else { return false };
        match rx.try_recv() {
            Err(TryRecvError::Empty) => {
                tx.wake_after(Duration::from_millis(40));
                return false;
            }
            Err(TryRecvError::Disconnected) => Some(Err("Meeting request interrupted.".to_string())),
            Ok(result) => Some(result),
        }
    };
    let state = &mut slot.calls;
    state.meeting_task = None;
    match result.unwrap_or_else(|| Err("Meeting request interrupted.".to_string())) {
        Ok(meeting) => {
            state.meeting = Some(meeting);
            state.meeting_error = None;
        }
        Err(error) => state.meeting_error = Some(error),
    }
    true
}

fn open_call(s: &mut App, tx: &mut Tx, sid: &str, mid: &str) {
    close_calls(s, tx);
    if !s.route.is_session(sid) {
        s.open(sid, tx);
    }
    let slot = s.kernel.slots.get_mut(&TEAMS);
    slot.highlighted_message = Some(mid.to_string());
    slot.reaction_version = slot.reaction_version.wrapping_add(1);
    crate::plugin_host::services::timeline::scroll_to_message(s, sid.to_string(), mid.to_string(), true, tx);
    tx.instant();
}

pub fn calls_dialog(s: &App, p: &Pal, cx: &Cx<App>) -> Vec<El> {
    let state = &s.kernel.slots.get(&TEAMS).calls;
    if !state.open {
        return Vec::new();
    }
    let kit = opencode_ui::palette::kit(p);
    let input = TextInput::new(&state.number).width(None).label(t!("rune.teams.phoneNumber")).placeholder("+1 555 0100")
        .on_edit_opt(|s: &mut App| Some(&mut s.kernel.slots.get_mut(&TEAMS).calls.number))
        .on_submit(|s: &mut App, _: &mut Tx| review_number(s))
        .build(&kit).key("teams-dial-number");
    let mut card = widgets::dialog_card(p, widgets::DialogKind::List)
        .key("teams-calls-dialog").label(t!("rune.teams.calls")).modal_tx(true, close_calls)
        .padding(16.0).gap(12.0)
        .child(row().w_full().center_y().gap(8.0)
            .child(text(t!("rune.teams.calls")).font(BODY_MED).color(p.text).grow(1.0))
            .child(control(p, "teams-calls-missed", if state.missed_only { t!("rune.teams.showAllCalls") } else { t!("rune.teams.missedOnly") }).on_press(|s: &mut App, tx: &mut Tx| {
                let state = &mut s.kernel.slots.get_mut(&TEAMS).calls;
                state.missed_only = !state.missed_only;
                tx.instant();
            }))
            .child(control(p, "teams-calls-close", t!("common.close")).on_press(close_calls)));
    let busy = state.meeting_task.is_some();
    let mut meet = col().key("teams-meet-now-section").w_full().gap(6.0)
        .child(text(t!("rune.teams.meetNow")).font(CAPTION).color(p.muted))
        .child(row().w_full().center_y().gap(8.0)
            .child(control(p, "teams-meet-now", if busy { t!("rune.teams.starting") } else { t!("rune.teams.meetNow") }).on_press(start_meeting)));
    if let Some(error) = &state.meeting_error {
        meet = meet.child(text(error.clone()).key("teams-meet-now-error").font(CAPTION).color(p.danger).wrap());
    }
    if let Some(meeting) = &state.meeting {
        let url = meeting.join_web_url.clone();
        let open_url = meeting.join_web_url.clone();
        meet = meet.child(col().key("teams-meet-now-result").w_full().gap(4.0).padding(8.0).radius(6.0).fill(p.layer1)
            .child(text(meeting.subject.clone()).key("teams-meet-now-subject").font(BODY_MED).color(p.text))
            .child(text(meeting.join_web_url.clone()).key("teams-meet-now-link").font(CAPTION).color(p.muted).wrap())
            .child(row().gap(8.0).center_y()
                .child(control(p, "teams-meet-now-copy", t!("ui.textField.copyLink")).on_press(move |s: &mut App, tx: &mut Tx| {
                    harness_log::record("copy", &[("url", &url)]);
                    tx.copy(url.clone());
                    crate::status_toast::succeed(s, "Meeting link copied", "");
                    tx.instant();
                }))
                .child(control(p, "teams-meet-now-open", t!("rune.teams.join")).fill(p.info.alpha(0.2)).on_press(move |_: &mut App, tx: &mut Tx| {
                    harness_log::open_url(tx, &open_url);
                    tx.instant();
                }))));
    }
    card = card.child(meet);
    let mut dial = col().key("teams-dialpad").w_full().gap(6.0)
        .child(text(t!("rune.teams.dialPad")).font(CAPTION).color(p.muted))
        .child(input)
        .child(row().gap(8.0).center_y()
            .child(control(p, "teams-dial-review", t!("rune.teams.reviewNumber")).on_press(|s: &mut App, tx: &mut Tx| {
                review_number(s);
                tx.instant();
            })));
    if let Some(error) = &state.error {
        dial = dial.child(text(error.clone()).key("teams-dial-error").font(CAPTION).color(p.danger));
    }
    if let Some(uri) = &state.review {
        dial = dial.child(text(uri.clone()).key("teams-dial-target").font(BODY).color(p.text))
            .child(row().gap(8.0).center_y()
                .child(control(p, "teams-dial-cancel", t!("common.cancel")).on_press(cancel_review))
                .child(control(p, "teams-dial-sms", t!("rune.teams.textAction")).on_press(confirm_sms))
                .child(control(p, "teams-dial-call", t!("rune.teams.callAction")).fill(p.info.alpha(0.2)).on_press(confirm_call)));
    }
    card = card.child(dial);
    let all = entries(s);
    let items: Vec<CallEntry> = all.into_iter().filter(|entry| !state.missed_only || entry.missed).collect();
    if items.is_empty() {
        card = card.child(text(if state.missed_only { t!("rune.teams.noMissedCalls") } else { t!("rune.teams.noRecentCalls") }).key("teams-calls-empty").font(BODY).color(p.muted));
    } else {
        let mut rows = col().w_full().gap(6.0).max_h(320.0).shrink();
        for entry in items {
            let sid = entry.sid.clone();
            let mid = entry.mid.clone();
            rows = rows.child(
                row().key(format!("teams-call-{}", entry.mid)).role("button")
                    .label(format!("Open call in {}", entry.title)).w_full().center_y().gap(8.0)
                    .radius(6.0).padding(8.0).fill(p.layer1).hover(p.hover)
                    .on_press(move |s: &mut App, tx: &mut Tx| open_call(s, tx, &sid, &mid))
                    .child(col().grow(1.0).shrink().min_w(0.0).gap(2.0)
                        .child(text(format!("{} · {}", entry.title, entry.sender)).font(BODY_MED).color(p.text).truncate())
                        .child(text(entry.label).key(format!("teams-call-label-{}", entry.mid)).font(CAPTION).color(if entry.missed { p.danger } else { p.muted }).truncate())),
            );
        }
        card = card.child(rows.scroll_bar_hover("teams-calls-scroll"));
    }
    widgets::sized_modal("teams-calls-view", p, widgets::DialogSize::Large, widgets::Fit::Anchored,
        widgets::dialog_window(cx, s.effective_zoom()), card)
}
