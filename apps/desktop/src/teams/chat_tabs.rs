use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

use opencode_kernel::AppOverlays;
use opencode_ui::widgets;
use opencode_i18n::t;
use rune::{Cx, El, Tx, col, row, text};

use teams_core::client::chat_tabs::{ChatApp, ChatTab, add_tab, installed_apps, list_tabs};

use super::lanes::synthetic_teams_dir;
use super::{BODY, BODY_MED, CAPTION, TEAMS};
use crate::App;
use crate::palette::Pal;

pub const CHAT_TABS_OVERLAY_ID: &str = "dialog.teams_chat_tabs";

#[derive(Default)]
pub(super) struct State {
    open: bool,
    chat_id: String,
    loading: bool,
    tabs: Vec<ChatTab>,
    apps: Vec<ChatApp>,
    task: Option<Receiver<Result<(Vec<ChatTab>, Vec<ChatApp>), String>>>,
    add_task: Option<Receiver<Result<ChatTab, String>>>,
    error: Option<String>,
    added: Option<String>,
}

pub(super) fn reset(s: &mut App) {
    let state = &mut s.kernel.slots.get_mut(&TEAMS).chat_tabs;
    if std::mem::take(&mut state.open) {
        s.on_overlay_closed(CHAT_TABS_OVERLAY_ID);
    }
}

pub fn close_chat_tabs(s: &mut App, tx: &mut Tx) {
    s.kernel.slots.get_mut(&TEAMS).chat_tabs.open = false;
    s.kernel.slots.get_mut(&TEAMS).chat_tabs.task = None;
    s.kernel.slots.get_mut(&TEAMS).chat_tabs.add_task = None;
    s.on_overlay_closed(CHAT_TABS_OVERLAY_ID);
    tx.instant();
}

fn action(p: &Pal, key: &str, label: &str) -> El {
    row().key(key.to_owned()).role("button").label(label.to_owned()).center().h(28.0).px(9.0).radius(6.0)
        .fill(p.layer1).hover(p.hover).child(text(label.to_owned()).font(CAPTION).color(p.text))
}

fn start_load(s: &mut App, tx: &mut Tx, sid: &str) {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let Some(chat_id) = slot.chat_by_session.get(sid).cloned() else { return };
    let Some(session) = slot.session.clone() else { return };
    let (send, recv) = channel();
    let dir = synthetic_teams_dir();
    let state = &mut slot.chat_tabs;
    state.open = true;
    state.chat_id = chat_id.clone();
    state.loading = true;
    state.tabs.clear();
    state.apps.clear();
    state.error = None;
    state.added = None;
    state.task = Some(recv);
    state.add_task = None;
    s.on_overlay_opened(CHAT_TABS_OVERLAY_ID, tx.focused().map(str::to_owned));
    std::thread::spawn(move || {
        let result = list_tabs(&session, &chat_id, dir.as_deref())
            .and_then(|tabs| Ok((tabs, installed_apps(&session, &chat_id, dir.as_deref())?)));
        let _ = send.send(result);
    });
    tx.wake_after(Duration::from_millis(40));
    tx.instant();
}

fn start_add(s: &mut App, tx: &mut Tx, app_id: String) {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    if slot.chat_tabs.add_task.is_some() {
        return;
    }
    let Some(session) = slot.session.clone() else { return };
    let chat_id = slot.chat_tabs.chat_id.clone();
    let (send, recv) = channel();
    let dir = synthetic_teams_dir();
    slot.chat_tabs.add_task = Some(recv);
    slot.chat_tabs.error = None;
    slot.chat_tabs.added = None;
    std::thread::spawn(move || {
        let _ = send.send(add_tab(&session, &chat_id, &app_id, dir.as_deref()));
    });
    tx.wake_after(Duration::from_millis(40));
    tx.instant();
}

pub fn header_add_tab(s: &App, p: &Pal, sid: &str) -> Option<El> {
    let slot = s.kernel.slots.get(&TEAMS);
    slot.session.as_ref()?;
    let chat = slot.chat_by_session.get(sid)?;
    if !chat.starts_with("19:") {
        return None;
    }
    let target = sid.to_owned();
    Some(action(p, "teams-chat-add-tab", t!("rune.teams.addTab")).label(t!("rune.teams.addTabToChat"))
        .on_press(move |s: &mut App, tx: &mut Tx| start_load(s, tx, &target)))
}

pub(super) fn poll(s: &mut App, tx: &mut Tx) -> bool {
    let (finishing, add_result) = {
        let slot = s.kernel.slots.get_mut(&TEAMS);
        match &slot.chat_tabs.add_task {
            None => (false, None),
            Some(rx) => match rx.try_recv() {
                Err(TryRecvError::Empty) => {
                    tx.wake_after(Duration::from_millis(40));
                    return false;
                }
                Err(TryRecvError::Disconnected) => (true, Some(Err("Tab request interrupted.".to_string()))),
                Ok(result) => (true, Some(result)),
            },
        }
    };
    if finishing {
        let slot = s.kernel.slots.get_mut(&TEAMS);
        let state = &mut slot.chat_tabs;
        state.add_task = None;
        match add_result.unwrap_or_else(|| Err("Tab request interrupted.".to_string())) {
            Ok(tab) => {
                if !state.tabs.iter().any(|existing| existing.id == tab.id) {
                    state.tabs.push(tab.clone());
                }
                state.added = Some(tab.display_name);
                state.error = None;
            }
            Err(error) => state.error = Some(error),
        }
        return true;
    }
    poll_load(s, tx)
}

fn poll_load(s: &mut App, tx: &mut Tx) -> bool {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let result = {
        let Some(rx) = &slot.chat_tabs.task else { return false };
        match rx.try_recv() {
            Err(TryRecvError::Empty) => {
                tx.wake_after(Duration::from_millis(40));
                return false;
            }
            Err(TryRecvError::Disconnected) => Some(Err("Tab lookup interrupted.".to_string())),
            Ok(result) => Some(result),
        }
    };
    let state = &mut slot.chat_tabs;
    state.task = None;
    state.loading = false;
    match result.unwrap_or_else(|| Err("Tab lookup interrupted.".to_string())) {
        Ok((tabs, apps)) => {
            state.tabs = tabs;
            state.apps = apps;
            state.error = None;
        }
        Err(error) => state.error = Some(error),
    }
    true
}

pub fn chat_tabs_dialog(s: &App, p: &Pal, cx: &Cx<App>) -> Vec<El> {
    let state = &s.kernel.slots.get(&TEAMS).chat_tabs;
    if !state.open {
        return Vec::new();
    }
    let busy = state.add_task.is_some();
    let mut card = widgets::dialog_card(p, widgets::DialogKind::Form)
        .key("teams-chat-tabs")
        .label(t!("rune.teams.addTab"))
        .modal_tx(true, close_chat_tabs)
        .padding(16.0)
        .gap(10.0)
        .child(row().w_full().center_y().gap(8.0)
            .child(text(t!("rune.teams.addTab")).font(BODY_MED).color(p.text).grow(1.0))
            .child(action(p, "teams-chat-tabs-close", t!("common.close")).on_press(close_chat_tabs)));
    if state.loading {
        card = card.child(text(t!("rune.teams.loadingTabs")).key("teams-chat-tabs-loading").font(BODY).color(p.muted));
    } else {
        if let Some(error) = &state.error {
            card = card.child(text(error.clone()).key("teams-chat-tabs-error").font(BODY).color(p.danger).wrap());
        }
        if let Some(added) = &state.added {
            card = card.child(text(t!("rune.teams.addedTab", name = added)).key("teams-chat-tab-added").font(BODY).color(p.info).wrap());
        }
        card = card.child(text(t!("rune.teams.tabsInChat", count = state.tabs.len())).font(CAPTION).color(p.faint));
        if state.tabs.is_empty() {
            card = card.child(text(t!("rune.teams.noTabs")).key("teams-chat-tabs-empty").font(BODY).color(p.muted));
        } else {
            let mut list = col().w_full().gap(4.0);
            for tab in &state.tabs {
                let subtitle = if tab.app_name.is_empty() { tab.web_url.clone() } else { tab.app_name.clone() };
                list = list.child(col().key(format!("teams-chat-tab-{}", tab.id)).w_full().gap(2.0).padding(8.0).radius(6.0).fill(p.layer1)
                    .child(text(tab.display_name.clone()).font(BODY).color(p.text).truncate())
                    .children((!subtitle.is_empty()).then(|| text(subtitle).font(CAPTION).color(p.muted).truncate())));
            }
            card = card.child(list);
        }
        card = card.child(text(t!("rune.teams.appsInChat")).font(CAPTION).color(p.faint));
        if state.apps.is_empty() {
            card = card.child(text(t!("rune.teams.noApps")).key("teams-chat-tabs-no-apps").font(BODY).color(p.muted).wrap());
        } else {
            let mut list = col().w_full().gap(4.0);
            for app in &state.apps {
                let app_id = app.id.clone();
                list = list.child(row().key(format!("teams-chat-app-{}", app.id)).w_full().center_y().gap(8.0).padding(8.0).radius(6.0).fill(p.layer1)
                    .child(text(app.display_name.clone()).font(BODY).color(p.text).grow(1.0).truncate())
                    .child(action(p, &format!("teams-chat-tab-add-{}", app.id), if busy { t!("rune.teams.adding") } else { t!("ui.common.add") })
                        .on_press(move |s: &mut App, tx: &mut Tx| start_add(s, tx, app_id.clone()))));
            }
            card = card.child(list);
        }
    }
    widgets::sized_modal("teams-chat-tabs-view", p, widgets::DialogSize::Normal, widgets::Fit::Anchored,
        widgets::dialog_window(cx, s.effective_zoom()), card)
}
