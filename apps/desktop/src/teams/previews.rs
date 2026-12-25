use std::collections::HashMap;
use std::time::{Duration, Instant};

use opencode_i18n::t;
use rune::{Block, El, Mark, SurfaceFit, TextEdit, Tx, col, el, row, text};
use teams_core::client::preview::{Card, Preview, Status, web_url};

use super::composer::active_session_id;
use super::images::{PREVIEW_DIR, photo_scope};
use super::lanes::synthetic_teams_dir;
use super::{BODY, BODY_MED, CAPTION, TEAMS, TeamsSlot};
use crate::App;
use crate::palette::Pal;

#[derive(Default)]
pub(super) struct State {
    pub drafts: HashMap<String, Draft>,
    pub edit: Option<Draft>,
    pub edited: HashMap<String, Option<Preview>>,
}

pub(super) struct Draft {
    preview: Preview,
    due: Option<Instant>,
}

impl Draft {
    pub fn existing(preview: Preview) -> Self {
        Self { preview, due: None }
    }

    fn schedule(url: String) -> Self {
        Self { preview: Preview::pending(url), due: Some(Instant::now() + Duration::from_millis(400)) }
    }
}

fn current<'a>(slot: &'a TeamsSlot, id: &str) -> Option<&'a Draft> {
    if slot.active_draft_session.as_deref() != Some(id) { return None; }
    if slot.editing.is_some() { slot.previews.edit.as_ref() } else { slot.previews.drafts.get(id) }
}

fn links(edit: &TextEdit) -> Vec<(usize, usize, &str)> {
    let mut links: Vec<_> = edit.marks().iter().filter_map(|mark| {
        let url = mark.mark.link_url()?;
        web_url(url).map(|_| (mark.start, mark.end, url))
    }).collect();
    let mut offset = 0;
    let separator = |c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '`');
    for word in edit.text.split_inclusive(separator) {
        offset += word.len();
        let token = word.trim_start_matches(['(', '[', '{', '\'']);
        let start = offset - token.len();
        let mut raw = token.trim_end_matches(separator).trim_end_matches(['.', ',', ';', ':', '!', '?', '\'', ']', '}']);
        if raw.ends_with(')') && raw.matches(')').count() > raw.matches('(').count() { raw = &raw[..raw.len()-1]; }
        if !raw.contains("://") || web_url(raw).is_none() { continue; }
        let end = start + raw.len();
        if edit.blocks().get(edit.line_of_byte(start)) == Some(&Block::Code)
            || edit.marks().iter().any(|m| m.start < end && start < m.end && matches!(m.mark, Mark::Code | Mark::Link(_))) {
            continue;
        }
        links.push((start, end, raw));
    }
    links.sort_by_key(|(start, ..)| *start);
    links
}

pub(super) fn snapshot(s: &App) -> (TextEdit, Option<Preview>) {
    let mut edit = (*s.composer).clone();
    let links = links(&s.composer);
    let slot = s.kernel.slots.get(&TEAMS);
    let preview = links.first().map(|&(_, _, url)| {
        active_session_id(s).and_then(|id| current(slot, id)).filter(|draft| draft.preview.url == url)
            .map_or_else(|| Preview::pending(url.to_owned()), |draft| draft.preview.clone())
    });
    for (start, end, url) in links {
        edit.set_selection(start, end);
        edit.set_link(Some(url));
    }
    (edit, preview)
}

pub(super) fn poll(s: &mut App, tx: &mut Tx) -> bool {
    let Some(id) = active_session_id(s) else { return false };
    let slot = s.kernel.slots.get(&TEAMS);
    if slot.active_draft_session.as_deref() != Some(id) || slot.session.is_none() { return false; }
    let next = links(&s.composer).first().map(|&(_, _, url)| url.to_owned());
    let before = current(slot, id);
    let changed = next.as_deref() != before.map(|d| d.preview.url.as_str());
    if !changed && !before.is_some_and(|d| matches!(d.preview.status, Status::Pending(_))) { return false; }
    let id = id.to_owned();
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let active = if slot.editing.is_some() {
        if changed { slot.previews.edit = next.map(Draft::schedule); }
        slot.previews.edit.as_mut()
    } else {
        if changed {
            if let Some(url) = next { slot.previews.drafts.insert(id.clone(), Draft::schedule(url)); }
            else { slot.previews.drafts.remove(&id); }
        }
        slot.previews.drafts.get_mut(&id)
    };
    let Some(active) = active else { return changed };
    if let Status::Pending(cell) = &active.preview.status {
        if let Some(result) = cell.get() {
            active.preview.status = result.clone().map_or(Status::Unavailable, Status::Ready);
            return true;
        }
        if let Some(due) = active.due {
            if let Some(delay) = due.checked_duration_since(Instant::now()) {
                tx.wake_after(delay);
                return changed;
            }
            let Some(session) = slot.session.clone() else { return changed };
            let mut pending = active.preview.clone();
            active.due = None;
            let synthetic = synthetic_teams_dir();
            std::thread::spawn(move || pending.resolve(&session, synthetic.as_deref()));
            tx.instant();
        }
        tx.wake_after(Duration::from_millis(60));
    }
    changed
}

fn remove(s: &mut App, tx: &mut Tx) {
    let Some(id) = active_session_id(s).map(str::to_owned) else { return };
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let draft = if slot.editing.is_some() { slot.previews.edit.as_mut() } else { slot.previews.drafts.get_mut(&id) };
    if let Some(draft) = draft {
        draft.preview.status = Status::Removed(match &draft.preview.status {
            Status::Ready(card) => Some(card.clone()),
            _ => None,
        });
        draft.due = None;
    }
    tx.focus("prompt", false);
    tx.instant();
}

fn card(s: &App, p: &Pal, url: &str, data: &Card, key: String) -> Option<El> {
    let host = web_url(url)?.host_str()?.to_owned();
    let title = data.title.clone().filter(|s| !s.is_empty()).unwrap_or_else(|| host.clone());
    let mut line = row().key(key).w_full().center_y().gap(10.0).padding(9.0)
        .radius(7.0).fill(p.layer2).hover(p.hover).role("button").label(format!("Open {title} on {host}"));
    if let Some(src) = data.thumbnail.as_deref().filter(|s| !s.is_empty()) {
        let scope = photo_scope(s.kernel.slots.get(&TEAMS).session.as_ref());
        let directory = format!("{PREVIEW_DIR}{scope}:{src}");
        if let Some(image) = s.composer_ext.attach.store.markdown.image(Some(&directory), "preview.jpg")
            && image.error().is_none() {
            line = line.child(el().key("teams-preview-thumbnail").size(84.0, 62.0).min_w(84.0)
                .radius(5.0).pixels_fit(image.pixels(), SurfaceFit::Fill));
        }
    }
    let mut details = col().grow(1.0).shrink().min_w(0.0).gap(4.0)
        .child(text(host).font(CAPTION).color(p.muted).truncate())
        .child(text(title).font(BODY_MED).color(p.text).truncate());
    if let Some(description) = data.description.as_ref().filter(|s| !s.is_empty()) {
        details = details.child(text(description.clone()).font(BODY).color(p.muted).truncate());
    }
    let url = url.to_owned();
    Some(line.child(details).on_press(move |_: &mut App, tx: &mut Tx| { crate::open_in::open_external(tx, &url); }))
}

pub(super) fn compose(s: &App, p: &Pal) -> Option<El> {
    let draft = current(s.kernel.slots.get(&TEAMS), active_session_id(s)?)?;
    let body = match &draft.preview.status {
        Status::Ready(data) => card(s, p, &draft.preview.url, data, "teams-compose-preview".into())?,
        Status::Pending(_) if draft.due.is_none() => text(t!("rune.teams.loadingLinkPreview")).font(CAPTION).color(p.muted),
        _ => return None,
    };
    Some(row().w_full().center_y().gap(6.0).child(body.grow(1.0).shrink())
        .child(row().key("teams-remove-preview").label(t!("rune.teams.removeUrlPreview")).help(t!("rune.teams.removeUrlPreview"))
            .role("button").size(28.0, 28.0).min_w(28.0).radius(5.0).center().hover(p.hover)
            .child(text("×").font(BODY_MED).color(p.text)).on_press(remove)))
}

pub(super) fn transcript(s: &App, p: &Pal, id: &str, meta: &serde_json::Value) -> Vec<El> {
    let state = &s.kernel.slots.get(&TEAMS).previews;
    let preview: Option<Preview> = state.edited.get(id).cloned()
        .unwrap_or_else(|| serde_json::from_value(meta["previewCard"].clone()).ok());
    if let Some(Preview { url, status: Status::Ready(data) }) = preview {
        return card(s, p, &url, &data, format!("teams-link-card-{id}-0")).into_iter().collect();
    }
    if state.edited.contains_key(id) || meta["hasPreviewProperty"] == true { return Vec::new(); }
    meta["links"].as_array().into_iter().flatten().enumerate().filter_map(|(idx, link)| {
        let data = Card { title: Some(link["title"].as_str()?.to_owned()), description: None, thumbnail: None, thumbnail_meta: None };
        card(s, p, link["url"].as_str()?, &data, format!("teams-link-card-{id}-{idx}"))
    }).collect()
}
