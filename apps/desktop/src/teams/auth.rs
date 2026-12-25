use std::time::Instant;

use rune::TextStyle;
use rune::{Cx, El, Tx, col, el, row, text};

use crate::App;
use crate::palette::Pal;

use super::{BODY, BODY_MED, TEAMS, enabled};
use super::images::sync_image_state;

pub fn auth_ui_active(s: &App) -> bool {
    if !enabled() || crate::headless() || crate::demo::requested() {
        return false;
    }
    let slot = s.kernel.slots.untracked(&TEAMS);
    slot.cache.is_some() && slot.session.is_none()
}

pub fn open_signin(s: &mut App, _tx: &mut Tx) {
    let native = {
        let slot = s.kernel.slots.get_mut(&TEAMS);
        slot.signin_sheet = true;
        slot.signin_started = Some(Instant::now());
        slot.signin_timed_out = false;
        slot.just_signed_in = false;
        slot.native.clone()
    };
    teams_core::signin::reload(&native);
}

pub fn close_signin(s: &mut App) {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    slot.signin_sheet = false;
    slot.just_signed_in = false;
    slot.signin_timed_out = false;
}

pub fn sign_out(s: &mut App) {
    super::schedule::reset(s);
    super::gif::reset(s);
    super::saved::reset(s);
    super::own_status::reset(s);
    super::profile_card::reset(s);
    super::calls::reset(s);
    super::chat_tabs::reset(s);
    super::reminders::reset(s);
    super::formatting::reset(s);
    teams_core::signin::silent_stop();
    let _ = teams_core::keychain::delete_session();
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let new_chat_open = slot.new_chat.take().is_some();
    slot.left_chats.clear();
    slot.uploads.clear();
    slot.realtime = Default::default();
    slot.controls = Default::default();
    slot.importance = Default::default();
    slot.lanes.settings.finish();
    slot.unread_version = slot.unread_version.wrapping_add(1);
    super::search::reset(slot);
    slot.session = None;
    slot.next_renew_at = None;
    slot.renewing = false;
    slot.auth_failed = false;
    slot.silent_tried = true;
    slot.silent_running = false;
    slot.signin_sheet = false;
    slot.just_signed_in = false;
    slot.signin_timed_out = false;
    if new_chat_open {
        opencode_kernel::AppOverlays::on_overlay_closed(s, super::NEW_CHAT_OVERLAY_ID);
    }
    sync_image_state(s);
}

pub fn force_signin_sheet(s: &mut App) {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    slot.signin_sheet = true;
    slot.signin_started = Some(Instant::now());
    slot.signin_timed_out = false;
    slot.just_signed_in = false;
}

fn sheet_button(p: &Pal, key: &str, label: &str, primary: bool, on_press: impl Fn(&mut App, &mut Tx) + 'static) -> El {
    row()
        .key(key.to_string())
        .role("button")
        .label(label.to_string())
        .h(32.0)
        .px(14.0)
        .center()
        .radius(6.0)
        .fill(if primary { p.text } else { p.layer2 })
        .hover(p.hover)
        .on_press(on_press)
        .child(text(label.to_string()).font(BODY_MED).color(if primary { p.bg_base } else { p.text }))
}

pub fn signin_dialog(s: &App, p: &Pal, _cx: &Cx<App>) -> Vec<El> {
    if !enabled() || crate::demo::requested() {
        return Vec::new();
    }
    let (open, just_signed, timed_out, name, native) = {
        let slot = s.kernel.slots.get(&TEAMS);
        (
            slot.signin_sheet,
            slot.just_signed_in,
            slot.signin_timed_out,
            slot.session.as_ref().map(|sess| sess.display_name.clone()),
            slot.native.clone(),
        )
    };
    if !open {
        return Vec::new();
    }
    let (title, subtitle) = if just_signed {
        ("Signed in".to_string(), format!("Signed in as {}. Your session is saved in this app's item in your Mac Keychain.", name.unwrap_or_default()))
    } else if timed_out {
        ("Sign in to Microsoft Teams".to_string(), "The sign-in page did not finish in time. Retry loads it again.".to_string())
    } else {
        (
            "Sign in to Microsoft Teams".to_string(),
            "Finish signing in in the page below, including any MFA prompt. This sheet continues on its own when Microsoft hands back your session. Tick \"Stay signed in\" if Microsoft offers it.".to_string(),
        )
    };
    let mut buttons: Vec<El> = Vec::new();
    if just_signed {
        buttons.push(sheet_button(p, "teams-signin-continue", "Continue", true, |s: &mut App, _tx: &mut Tx| {
            close_signin(s);
        }));
    } else {
        if timed_out {
            buttons.push(sheet_button(p, "teams-signin-retry", "Retry", true, |s: &mut App, tx: &mut Tx| {
                open_signin(s, tx);
            }));
        }
        buttons.push(sheet_button(p, "teams-signin-cancel", "Cancel", false, |s: &mut App, _tx: &mut Tx| {
            close_signin(s);
        }));
    }
    let mut body = col()
        .key("teams-signin-card")
        .w(760.0)
        .padding(20.0)
        .gap(12.0)
        .child(text(title).font(TextStyle::new(16.0, 530.0).lh(20.0)).color(p.text))
        .child(text(subtitle).font(BODY).color(p.muted).wrap());
    if !just_signed {
        body = body.child(
            el()
                .key("teams-signin-slot")
                .w_full()
                .h(420.0)
                .radius(6.0)
                .fill(p.layer2)
                .native_view(&native),
        );
    }
    body = body.child(row().key("teams-signin-buttons").w_full().gap(8.0).justify_end().children(buttons));
    let card = opencode_ui::widgets::dialog_card(p, opencode_ui::widgets::DialogKind::Form).child(body);
    opencode_ui::widgets::modal("teams-signin", p, card, None)
}
