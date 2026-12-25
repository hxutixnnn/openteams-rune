use opencode_kernel::AppOverlays;
use opencode_ui::widgets;
use opencode_i18n::t;
use rune::{Cx, El, Tx, col, row, text};
use rune_kit::ScrollBar;

use super::lanes::synthetic_teams_dir;
use super::util::session_id_for;
use super::{BODY, BODY_MED, CAPTION, TEAMS};
use crate::App;
use crate::palette::Pal;

pub const ACTIVITY_OVERLAY_ID: &str = "dialog.teams_activity";

#[derive(Default)]
pub(super) struct State {
    open: bool,
}

struct Entry {
    mid: String,
    sid: String,
    sender: String,
    preview: String,
    kind: &'static str,
    at: i64,
}

pub(super) fn reset(s: &mut App) {
    let state = &mut s.kernel.slots.get_mut(&TEAMS).activity;
    if std::mem::take(&mut state.open) {
        s.on_overlay_closed(ACTIVITY_OVERLAY_ID);
    }
}

pub fn close_activity(s: &mut App, tx: &mut Tx) {
    s.kernel.slots.get_mut(&TEAMS).activity.open = false;
    s.on_overlay_closed(ACTIVITY_OVERLAY_ID);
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
    Some(control(p, "teams-activityfeed", t!("rune.teams.activity")).on_press(|s: &mut App, tx: &mut Tx| {
        s.kernel.slots.get_mut(&TEAMS).activity.open = true;
        s.on_overlay_opened(ACTIVITY_OVERLAY_ID, tx.focused().map(str::to_owned));
        tx.instant();
    }))
}

fn entries(s: &App) -> Vec<Entry> {
    let messages = &s.fixture_run.fixture["teams"]["messages"];
    let Some(map) = messages.as_object() else { return Vec::new() };
    let mut out = Vec::new();
    for (mid, meta) in map {
        let Some(chat) = meta["chatId"].as_str().filter(|chat| !chat.is_empty()) else { continue };
        let sid = session_id_for(chat);
        if !s.sessions.iter().any(|info| info.id.as_str() == sid) {
            continue;
        }
        if meta["deleted"] == true {
            continue;
        }
        let kind = if meta["mentionsMe"] == true {
            "mention"
        } else if meta["isReply"] == true {
            "reply"
        } else if meta["reactions"].as_array().is_some_and(|items| !items.is_empty()) {
            "reaction"
        } else {
            continue;
        };
        out.push(Entry {
            mid: mid.clone(),
            sid,
            sender: meta["sender"].as_str().unwrap_or(t!("rune.teams.unknown")).to_string(),
            preview: meta["preview"].as_str().unwrap_or("").to_string(),
            kind,
            at: meta["at"].as_i64().unwrap_or(0),
        });
    }
    out.sort_by(|a, b| b.at.cmp(&a.at));
    out.truncate(50);
    out
}

pub fn activity_dialog(s: &App, p: &Pal, cx: &Cx<App>) -> Vec<El> {
    let state = &s.kernel.slots.get(&TEAMS).activity;
    let _ = s.kernel.slots.get(&TEAMS).unread_version;
    let _ = s.kernel.slots.get(&TEAMS).reaction_version;
    if !state.open {
        return Vec::new();
    }
    let items = entries(s);
    let mut card = widgets::dialog_card(p, widgets::DialogKind::List)
        .key("teams-activity-dialog")
        .label(t!("rune.teams.teamsActivity"))
        .modal_tx(true, close_activity)
        .padding(16.0)
        .gap(12.0)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(8.0)
                .child(text(t!("rune.teams.activity")).font(BODY_MED).color(p.text).grow(1.0))
                .child(control(p, "teams-activity-close", t!("common.close")).on_press(close_activity)),
        );
    if items.is_empty() {
        card = card.child(text(t!("rune.teams.activityEmpty")).key("teams-activity-empty").font(BODY).color(p.muted));
    } else {
        let mut rows = col().w_full().gap(6.0).max_h(440.0).shrink();
        for item in items {
            let kind_label = match item.kind {
                "mention" => t!("rune.teams.mentionedYou"),
                "reply" => t!("rune.teams.replied"),
                _ => t!("rune.teams.reacted"),
            };
            let mid = item.mid.clone();
            let sid = item.sid.clone();
            rows = rows.child(
                row()
                    .key(format!("teams-activity-item-{}", item.mid))
                    .role("button")
                    .label(format!("Open activity from {}", item.sender))
                    .w_full()
                    .center_y()
                    .gap(8.0)
                    .radius(6.0)
                    .padding(8.0)
                    .fill(p.layer1)
                    .hover(p.hover)
                    .on_press(move |s: &mut App, tx: &mut Tx| {
                        close_activity(s, tx);
                        let slot = s.kernel.slots.get_mut(&TEAMS);
                        slot.highlighted_message = Some(mid.clone());
                        slot.reaction_version = slot.reaction_version.wrapping_add(1);
                        crate::plugin_host::services::timeline::scroll_to_message(s, sid.clone(), mid.clone(), true, tx);
                        tx.instant();
                    })
                    .child(
                        row()
                            .px(6.0)
                            .py(2.0)
                            .radius(4.0)
                            .fill(p.info.alpha(0.16))
                            .child(text(kind_label).font(CAPTION).color(p.info)),
                    )
                    .child(
                        col()
                            .grow(1.0)
                            .shrink()
                            .min_w(0.0)
                            .gap(2.0)
                            .child(text(item.sender).font(BODY_MED).color(p.text).truncate())
                            .child(text(item.preview).font(BODY).color(p.muted).truncate()),
                    ),
            );
        }
        card = card.child(rows.scroll_bar_hover("teams-activity-scroll"));
    }
    widgets::sized_modal(
        "teams-activity-view",
        p,
        widgets::DialogSize::Large,
        widgets::Fit::Anchored,
        widgets::dialog_window(cx, s.effective_zoom()),
        card,
    )
}
