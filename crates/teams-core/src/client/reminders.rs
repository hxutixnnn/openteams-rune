use std::path::Path;
use std::time::Duration;

use base64::{Engine, engine::general_purpose::STANDARD_NO_PAD};
use serde_json::json;

use super::{esc, new_chat::synthetic_response, write_synthetic_outbound};
#[cfg(unix)]
use super::{status::parse_input, time::local_day};
use crate::domain::Session;
use crate::lanes::messaging_base;

const WRITE_ERROR: &str = "A reminder could not be set.";
const REMOVE_ERROR: &str = "Could not remove the reminder.";

fn agent() -> ureq::Agent {
    ureq::Agent::new_with_config(ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(15))).max_redirects(0).build())
}

pub fn set(session: &Session, chat: &str, root: &str, message_id: &str, due: Option<i64>, dir: Option<&Path>) -> Result<(), String> {
    let error = if due.is_some() { WRITE_ERROR } else { REMOVE_ERROR };
    if chat.is_empty() || root.is_empty() || due.is_some_and(|at| at <= 0) {
        return Err(error.into());
    }
    let mid = message_id.parse::<u64>().map_err(|_| error)?;
    let url = format!("{}/v1/users/ME/conversations/{}/rcmetadata/{}",
        messaging_base(session)?, esc(chat), esc(root));
    let body = match due {
        Some(at) => json!({"r":at, "mid":mid}),
        None => json!({"dr":true, "mid":mid}),
    };
    let mut random = [0u8; 16];
    getrandom::fill(&mut random).map_err(|_| error)?;
    let correlation = format!("{}.0", STANDARD_NO_PAD.encode(random));
    let headers = std::collections::BTreeMap::from([
        ("X-MS-Migration", "True"),
        ("X-Ms-Test-User", "False"),
        ("content-type", "application/json"),
        ("ms-cv", correlation.as_str()),
    ]);
    let status = if let Some(dir) = dir {
        synthetic_response(dir, "reminder-write.json", json!({"type":"reminder_write", "method":"PUT",
            "url":url, "headers":headers, "body":body})).map_err(|_| error)?["status"].as_u64()
    } else {
        if session.messaging_token.is_empty() { return Err(error.into()); }
        let mut request = agent().put(&url).header("Authorization", format!("Bearer {}", session.messaging_token));
        for (key, value) in &headers { request = request.header(*key, *value); }
        Some(request.send_json(body).map_err(|_| error)?.status().as_u16() as u64)
    };
    if status == Some(200) { Ok(()) } else { Err(error.into()) }
}

#[cfg(unix)]
pub fn custom_time(input: &str, now: i64) -> Result<i64, &'static str> {
    let at = parse_input(input).ok_or("Use a valid local date and time (YYYY-MM-DD HH:MM).")?;
    if at <= now { return Err("Choose a future time."); }
    if local_day(at as u64) > local_day(now as u64) + 120 { return Err("Choose a date within 120 days."); }
    Ok(at)
}

#[cfg(not(unix))]
pub fn custom_time(_input: &str, _now: i64) -> Result<i64, &'static str> {
    Err("Reminders are not supported on this platform.")
}

#[cfg(unix)]
pub fn preset(name: &str, now: i64) -> Option<i64> {
    match name {
        "now" => Some(now),
        "later_today" => Some(later_today(now)),
        "tomorrow" => Some(tomorrow(now)),
        "next_week" => Some(next_week(now)),
        _ => None,
    }
}

#[cfg(not(unix))]
pub fn preset(_name: &str, _now: i64) -> Option<i64> {
    None
}

#[cfg(unix)]
fn local(ms: i64) -> Option<libc::tm> {
    let secs = ms.div_euclid(1000) as libc::time_t;
    let mut tm = std::mem::MaybeUninit::<libc::tm>::uninit();
    let got = unsafe { libc::localtime_r(&secs, tm.as_mut_ptr()) };
    if got.is_null() { None } else { Some(unsafe { tm.assume_init() }) }
}

#[cfg(unix)]
fn make(mut tm: libc::tm) -> i64 {
    tm.tm_isdst = -1;
    let secs = unsafe { libc::mktime(&mut tm) };
    secs.saturating_mul(1000) as i64
}

#[cfg(unix)]
fn later_today(now: i64) -> i64 {
    let Some(mut tm) = local(now.saturating_add(3_600_000)) else { return now.saturating_add(3_600_000) };
    if tm.tm_min < 15 {
        tm.tm_min = 0;
    } else if tm.tm_min < 45 {
        tm.tm_min = 30;
    } else {
        tm.tm_min = 0;
        tm.tm_hour += 1;
    }
    tm.tm_sec = 0;
    make(tm)
}

#[cfg(unix)]
fn tomorrow(now: i64) -> i64 {
    let Some(mut tm) = local(now) else { return now.saturating_add(86_400_000) };
    tm.tm_mday += 1;
    tm.tm_hour = 9;
    tm.tm_min = 0;
    tm.tm_sec = 0;
    make(tm)
}

#[cfg(unix)]
fn next_week(now: i64) -> i64 {
    let Some(mut tm) = local(now) else { return now.saturating_add(7 * 86_400_000) };
    tm.tm_mday += 7;
    let normalized = make(tm);
    let Some(mut monday) = local(normalized) else { return normalized };
    monday.tm_mday -= (monday.tm_wday + 6) % 7;
    monday.tm_hour = 9;
    monday.tm_min = 0;
    monday.tm_sec = 0;
    make(monday)
}

pub fn record_due(path: &std::ffi::OsStr, chat: &str, id: &str, at: i64) {
    write_synthetic_outbound(path, &json!({"type":"reminder_due", "chat":chat, "messageId":id, "at":at}));
}

pub fn record_schedule(path: &std::ffi::OsStr, identifier: &str, chat: &str, id: &str, due: i64, title: &str, body: &str, sound: bool) {
    write_synthetic_outbound(path, &json!({"type":"reminder_schedule", "identifier":identifier, "chat":chat, "messageId":id, "due":due, "title":title, "body":body, "sound":sound}));
}

pub fn record_cancel(path: &std::ffi::OsStr, identifier: &str, chat: &str, id: &str) {
    write_synthetic_outbound(path, &json!({"type":"reminder_cancel", "identifier":identifier, "chat":chat, "messageId":id}));
}

pub fn record_reconciled(path: &std::ffi::OsStr, chat: &str, id: &str, due: i64) {
    write_synthetic_outbound(path, &json!({"type":"reminder_reconciled", "chat":chat, "messageId":id, "due":due}));
}

