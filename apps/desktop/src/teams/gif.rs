use std::collections::HashMap;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use opencode_kernel::AppOverlays;
use opencode_ui::widgets;
use opencode_i18n::t;
use rune::{Cx, El, SurfaceFit, TextEdit, Tx, col, el, row, text};
use rune_kit::TextInput;
use teams_core::client::gif::{self, Gif, Item, Policy};

use super::{BODY, BODY_MED, CAPTION, TEAMS, composer::active_session_id, lanes::synthetic_teams_dir};
use crate::App;
use crate::palette::Pal;

pub(crate) const OVERLAY: &str = "dialog.teams_gif";
const BATCH: usize = 6;

enum Results {
    Debounce(Instant),
    Loading(Receiver<Result<Vec<Item>, String>>),
    Loaded(Vec<Item>, usize),
    Failed,
}

struct Picker {
    owner: String,
    query: TextEdit,
    results: Results,
}

#[derive(Default)]
pub(super) struct State {
    pub policy: Policy,
    pub drafts: HashMap<String, Gif>,
    id: String,
    refresh: Option<Instant>,
    request: Option<Receiver<(String, Result<Policy, String>)>>,
    picker: Option<Picker>,
}

pub(super) fn reset(s: &mut App) {
    let state = std::mem::take(&mut s.kernel.slots.get_mut(&TEAMS).gif);
    if state.picker.is_some() { s.on_overlay_closed(OVERLAY); }
}

pub(crate) fn available(s: &App) -> bool {
    let slot = s.kernel.slots.get(&TEAMS);
    slot.gif.policy.rating.is_some() && slot.editing.is_none()
        && active_session_id(s).is_some_and(|sid| slot.active_draft_session.as_deref() == Some(sid))
}

pub(super) fn draft(s: &App) -> Option<&Gif> {
    let slot = s.kernel.slots.get(&TEAMS);
    if slot.editing.is_some() { return None; }
    slot.gif.drafts.get(active_session_id(s)?)
}

pub(crate) fn close(s: &mut App, tx: &mut Tx) {
    s.kernel.slots.get_mut(&TEAMS).gif.picker = None;
    s.on_overlay_closed(OVERLAY);
    tx.instant();
}

fn search(s: &mut App, tx: &mut Tx) {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let (Some(session), Some(picker), Some(rating)) = (slot.session.clone(), &mut slot.gif.picker, slot.gif.policy.rating) else { return };
    let query = picker.query.text.trim().to_lowercase();
    let id = slot.gif.id.clone();
    let locale = opencode_i18n::locale().tag();
    let dir = synthetic_teams_dir();
    let (send, rx) = channel();
    picker.results = Results::Loading(rx);
    std::thread::spawn(move || {
        let _ = send.send(gif::search(&session, dir.as_deref(), &id, rating, &query, locale));
    });
    tx.wake_after(Duration::from_millis(35));
}

pub(super) fn poll(s: &mut App, tx: &mut Tx) -> bool {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let Some(session) = &slot.session else { return false };
    let now = Instant::now();
    let state = &mut slot.gif;
    if state.request.is_none() && state.refresh.is_none_or(|at| at <= now) {
        let dir = synthetic_teams_dir();
        if dir.as_ref().is_some_and(|dir| !dir.join("gif_policy.json").is_file()) {
            state.refresh = Some(now + Duration::from_secs(7200));
            return false;
        }
        let session = session.clone();
        let mut id = state.id.clone();
        let startup = state.refresh.is_none();
        let (send, rx) = channel();
        state.request = Some(rx);
        std::thread::spawn(move || {
            let policy = gif::policy(&session, dir.as_deref(), &mut id, startup);
            let _ = send.send((id, policy));
        });
    }
    if let Some(rx) = &state.request {
        match rx.try_recv() {
            Err(TryRecvError::Empty) => tx.wake_after(Duration::from_millis(50)),
            result => {
                let (id, policy) = result.unwrap_or_else(|_| (String::new(), Err("Interrupted".into())));
                state.id = id;
                state.request = None;
                state.refresh = Some(now + Duration::from_secs(if policy.is_ok() { 7200 } else { 60 }));
                let previous = state.policy;
                state.policy = policy.unwrap_or_default();
                if previous != state.policy {
                    slot.reaction_version = slot.reaction_version.wrapping_add(1);
                    if state.picker.is_some() { close(s, tx); }
                    return true;
                }
            }
        }
    }
    let Some(picker) = &mut state.picker else { return false };
    if slot.active_draft_session.as_ref() != Some(&picker.owner) || slot.editing.is_some() {
        close(s, tx);
        return true;
    }
    match &picker.results {
        Results::Debounce(at) if now >= *at => {
            search(s, tx);
            return true;
        }
        Results::Debounce(at) => tx.wake_after(*at - now),
        Results::Loading(rx) => match rx.try_recv() {
            Err(TryRecvError::Empty) => tx.wake_after(Duration::from_millis(35)),
            result => {
                picker.results = match result {
                    Ok(Ok(items)) => Results::Loaded(items, BATCH),
                    _ => Results::Failed,
                };
                return true;
            }
        },
        _ => {}
    }
    false
}

pub(crate) fn button(p: &Pal) -> El {
    row().key("teams-gif").role("button").label("GIF").help(t!("rune.teams.chooseGif")).center().size(34.0, 28.0)
        .radius(6.0).hover(p.hover).child(text("GIF").font(BODY_MED).color(p.text))
        .on_press(|s: &mut App, tx: &mut Tx| {
            if !available(s) { return; }
            let Some(owner) = active_session_id(s).map(str::to_owned) else { return };
            s.kernel.slots.get_mut(&TEAMS).gif.picker = Some(Picker {
                owner, query: TextEdit::default(), results: Results::Debounce(Instant::now()),
            });
            s.composer.focused = false;
            s.on_overlay_opened(OVERLAY, tx.focused().map(str::to_owned));
            search(s, tx);
            tx.focus("gif-search", false);
            tx.instant();
        })
}

fn image(s: &App, p: &Pal, url: &str, label: &str, w: f32, h: f32) -> El {
    let tile = el().size(w, h).fill(p.layer2).radius(6.0).center();
    match s.composer_ext.attach.store.markdown.read_image(None, url) {
        Ok(Some(img)) if img.is_ready() && img.error().is_none() => tile.pixels_fit(img.pixels(), SurfaceFit::Fit),
        _ => tile.child(text(label.to_owned()).font(CAPTION).color(p.muted).truncate()),
    }
}

pub(super) fn inline(s: &App, p: &Pal, id: &str, meta: &serde_json::Value, body: El) -> El {
    let mut content = col().min_w(0.0).gap(4.0);
    if meta["gifOnly"] != true { content = content.child(body); }
    if !s.kernel.slots.get(&TEAMS).gif.policy.display {
        return content.child(text("GIF").font(CAPTION).color(p.muted));
    }
    for (index, src) in meta["gifs"].as_array().into_iter().flatten().filter_map(serde_json::Value::as_str).enumerate() {
        content = content.child(image(s, p, src, "GIF", 240.0, 160.0).shrink().label("GIF")
            .key(format!("teams-gif-{id}-{index}")));
    }
    content
}

pub(super) fn chip(s: &App, p: &Pal) -> Option<El> {
    let gif = draft(s)?;
    let owner = active_session_id(s)?.to_owned();
    let allowed = s.kernel.slots.get(&TEAMS).gif.policy.rating == Some(gif.rating);
    let mut chip = row().key("gif-draft").h(62.0).px(6.0).gap(8.0).center_y().radius(6.0).fill(p.layer2);
    if allowed { chip = chip.child(image(s, p, &gif.src, "GIF", 76.0, 54.0)); }
    let name = if allowed { gif.title.clone() } else { t!("rune.teams.gifUnavailable").to_string() };
    Some(chip.child(text(name).w(170.0).font(CAPTION).color(p.text).truncate())
        .child(row().key("gif-remove").role("button").label(t!("rune.teams.removeGif")).size(26.0, 26.0).center().radius(5.0).hover(p.hover)
            .child(text("×").font(BODY_MED).color(p.text))
            .on_press(move |s: &mut App, tx: &mut Tx| {
                if active_session_id(s) == Some(&owner) {
                    s.kernel.slots.get_mut(&TEAMS).gif.drafts.remove(&owner);
                    tx.focus("prompt", false);
                }
            })))
}

fn pick(s: &mut App, tx: &mut Tx, src: &str) {
    if !available(s) { return; }
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let state = &mut slot.gif;
    let Some(picker) = &state.picker else { return };
    if slot.active_draft_session.as_ref() != Some(&picker.owner) { return; }
    let Results::Loaded(items, _) = &picker.results else { return };
    let Some(item) = items.iter().find(|item| item.gif.src == src) else { return };
    state.drafts.insert(picker.owner.clone(), item.gif.clone());
    close(s, tx);
    tx.focus("prompt", false);
}

fn more(s: &mut App, far: bool) -> bool {
    if far { return false; }
    if let Some(picker) = &mut s.kernel.slots.get_mut(&TEAMS).gif.picker
        && let Results::Loaded(items, visible) = &mut picker.results && *visible < items.len() {
        *visible += BATCH;
        return true;
    }
    false
}

fn grid(s: &App, p: &Pal, items: &[Item], visible: usize) -> El {
    let mut grid = col().key("gif-grid").gap(8.0).w_full();
    for (index, pair) in items[..items.len().min(visible)].chunks(2).enumerate() {
        let mut line = row().gap(8.0).h(140.0).w_full();
        for (column, item) in pair.iter().enumerate() {
            let src = item.gif.src.clone();
            line = line.child(image(s, p, &item.preview, &item.gif.title, 210.0, 140.0).shrink().min_w(0.0)
                .key(format!("gif-result-{}", index * 2 + column)).role("button").label(item.gif.title.clone())
                .help(item.gif.title.clone()).hover(p.hover).on_press(move |s: &mut App, tx: &mut Tx| pick(s, tx, &src)));
        }
        grid = grid.child(line);
    }
    let viewport = col().w_full().h(340.0).shrink().min_h(0.0).on_scroll_tail_gap_if(40.0, more);
    session_view::scroller::scroller("gif-results").build::<App>(p, viewport, grid)
}

pub(crate) fn dialog(s: &App, p: &Pal, cx: &Cx<App>) -> Vec<El> {
    let Some(picker) = &s.kernel.slots.get(&TEAMS).gif.picker else { return Vec::new() };
    let kit = opencode_ui::palette::kit(p);
    let mut card = widgets::dialog_card(p, widgets::DialogKind::Form)
        .key("gif-card").label(t!("rune.teams.chooseGif")).modal_tx(true, close).padding(16.0).gap(10.0)
        .child(row().center_y().child(text(t!("rune.teams.gifs")).font(BODY_MED).color(p.text))
            .child(el().grow(1.0)).child(text(t!("rune.teams.poweredByGiphy")).font(CAPTION).color(p.muted))
            .child(row().key("gif-close").role("button").label(t!("common.close")).size(28.0, 28.0).center().radius(5.0)
                .hover(p.hover).child(text("×").font(BODY_MED).color(p.text)).on_press(close)))
        .child(TextInput::new(&picker.query).width(None).large().label(t!("rune.teams.searchGifs")).placeholder(t!("rune.teams.searchGifs"))
            .on_edit_opt(|s: &mut App| Some(&mut s.kernel.slots.get_mut(&TEAMS).gif.picker.as_mut()?.query))
            .on_change(|s: &mut App, tx: &mut Tx| {
                if let Some(picker) = &mut s.kernel.slots.get_mut(&TEAMS).gif.picker {
                    let delay = Duration::from_millis(280);
                    picker.results = Results::Debounce(Instant::now() + delay);
                    tx.wake_after(delay);
                }
            }).on_submit(search).build(&kit).key("gif-search"))
        .child(text(if picker.query.text.trim().is_empty() { t!("rune.teams.trending") } else { t!("rune.teams.searchResults") }).font(BODY_MED).color(p.text));
    card = card.child(match &picker.results {
        Results::Loaded(items, _) if items.is_empty() => text(t!("rune.teams.noGifs")).font(BODY).color(p.muted),
        Results::Loaded(items, visible) => grid(s, p, items, *visible),
        Results::Failed => row().gap(12.0).center_y().child(text(t!("rune.teams.couldNotLoadGifs")).font(BODY).color(p.danger))
            .child(row().key("gif-retry").role("button").label(t!("rune.teams.retry")).h(28.0).px(6.0).center()
                .child(text(t!("rune.teams.retry")).font(BODY_MED).color(p.info)).on_press(search)),
        _ => text(t!("rune.teams.loadingGifs")).font(BODY).color(p.muted),
    });
    widgets::sized_modal("gif-picker", p, widgets::DialogSize::Tall, widgets::Fit::Anchored,
        widgets::dialog_window(cx, s.effective_zoom()), card)
}
