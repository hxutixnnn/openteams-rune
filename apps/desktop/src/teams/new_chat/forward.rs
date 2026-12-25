use std::sync::mpsc::channel;

use opencode_i18n::t;
use rune::{El, Tx, col, row, text};
use rune_kit::ScrollBar;
use teams_core::client::{self, forward};
use teams_core::domain::Session;

use super::{NewChat, Stage, close_new_chat, show, synthetic_teams_dir};
use crate::App;
use crate::palette::Pal;
use crate::teams::{BODY, BODY_MED, CAPTION, TEAMS};

pub(super) struct Draft {
    source: String,
    message: String,
    author: String,
    title: String,
    snippet: String,
    choices: Vec<(String, String)>,
    pub chats: Vec<(String, String)>,
    pub people_id: String,
}

pub(super) struct Outcome {
    existing: Option<String>,
    accepted: Vec<String>,
    error: Option<String>,
}

pub(in crate::teams) fn can_forward(s: &App, meta: &serde_json::Value) -> bool {
    let slot = s.kernel.slots.get(&TEAMS);
    slot.session.is_some() && !slot.message_deleted(meta) && meta["messageId"].as_str().is_some_and(|id| {
        !id.is_empty() && !id.starts_with("outbox") && !id.starts_with("sent")
    })
}

pub(in crate::teams) fn open_forward(s: &mut App, tx: &mut Tx, sid: &str, mid: &str) {
    let slot = s.kernel.slots.get(&TEAMS);
    let meta = &s.fixture_run.fixture["teams"]["messages"][mid];
    if !can_forward(s, meta) || slot.new_chat.is_some() { return; }
    let (Some(cache), Some(source), Some(message)) = (&slot.cache, slot.chat_by_session.get(sid), meta["messageId"].as_str()) else { return };
    let all = cache.load_chats();
    let title = all.iter().find(|chat| chat.id == *source).map_or(t!("rune.teams.chats"), |chat| &chat.title);
    let draft = Draft {
        source: source.clone(), message: message.to_owned(), title: title.to_owned(),
        author: meta["sender"].as_str().filter(|v| !v.is_empty()).unwrap_or(t!("rune.teams.unknown")).to_owned(),
        snippet: slot.edited_text.get(mid).cloned().unwrap_or_else(|| meta["preview"].as_str().unwrap_or("").to_owned()),
        choices: all.into_iter().filter(|c| c.thread_type.eq_ignore_ascii_case("chat") && !c.title.is_empty())
            .map(|c| (c.id, c.title)).collect(),
        chats: Vec::new(), people_id: String::new(),
    };
    show(s, tx, NewChat { forward: Some(draft), ..Default::default() });
}

fn toggle(s: &mut App, tx: &mut Tx, id: &str) {
    let Some(draft) = &mut s.kernel.slots.get_mut(&TEAMS).new_chat else { return };
    if draft.creating() || !draft.selected.is_empty() { return; }
    let Some(f) = &mut draft.forward else { return };
    if let Some(index) = f.chats.iter().position(|(value, _)| value == id) {
        f.chats.remove(index);
    } else {
        f.chats.push((id.to_owned(), client::new_client_message_id()));
    }
    draft.query.replace_text("");
    draft.stage = Stage::Idle;
    tx.focus("new-chat-query", false);
    tx.instant();
}

impl Draft {
    pub fn preview(&self, p: &Pal, draft: &NewChat) -> El {
        let mut view = col().w_full().gap(6.0)
            .child(col().key("teams-forward-original").w_full().padding(10.0).gap(4.0).radius(8.0).fill(p.layer1)
                .child(text(format!("{} · {}", self.author, self.title)).font(BODY_MED).color(p.text).truncate())
                .child(text(self.snippet.clone()).font(BODY).color(p.muted).truncate()));
        if draft.selected.len() > 1 {
            view = view.child(text(t!("rune.teams.groupForwardNotice")).font(CAPTION).color(p.muted));
        }
        if !self.chats.is_empty() {
            let mut selected = col().w_full().gap(4.0);
            for (id, name) in self.choices.iter().filter(|(id, _)| self.chats.iter().any(|(target, _)| target == id)) {
                let id = id.clone();
                let chip = row().key(format!("teams-forward-remove-{id}")).role("button").label(format!("Remove {name}"))
                    .radius(8.0).fill(p.info.alpha(0.14)).hover(p.hover).px(10.0).h(26.0).center_y()
                    .child(text(format!("{name}  ×")).font(BODY).color(p.text).truncate());
                selected = selected.child(if draft.creating() { chip } else {
                    chip.on_press(move |s: &mut App, tx: &mut Tx| toggle(s, tx, &id))
                });
            }
            view = view.child(selected.max_h(90.0).scroll_bar_hover("teams-forward-selected"));
        }
        view
    }

    pub fn options(&self, p: &Pal, draft: &NewChat) -> Option<El> {
        let needle = draft.query.text.trim().to_lowercase();
        let mut list = col().w_full().gap(2.0);
        let mut count = 0;
        for (id, title) in &self.choices {
            if self.chats.iter().any(|(target, _)| target == id) || !title.to_lowercase().contains(&needle) { continue; }
            let target = id.clone();
            list = list.child(row().key(format!("teams-forward-chat-{id}")).role("button").label(format!("Add chat {title}"))
                .w_full().center_y().radius(6.0).hover(p.hover).px(10.0).h(32.0).gap(8.0)
                .child(text(title.clone()).font(BODY_MED).color(p.text).grow(1.0).shrink().truncate())
                .child(text(t!("rune.teams.chats")).font(CAPTION).color(p.muted))
                .on_press(move |s: &mut App, tx: &mut Tx| toggle(s, tx, &target)));
            count += 1;
        }
        (count > 0).then(|| list.max_h(132.0).shrink().scroll_bar_hover("teams-forward-chats"))
    }
}

pub(super) fn submit(draft: &mut NewChat, session: Session, tx: &mut Tx) {
    let Some(f) = &draft.forward else { return };
    let note = match forward::note_html(&draft.message.text) {
        Ok(value) => value,
        Err(error) => { draft.stage = Stage::Error(error); return; }
    };
    let (source, message) = (f.source.clone(), f.message.clone());
    let people = draft.selected.clone();
    let mut existing = draft.existing.clone();
    let mut chats = f.chats.clone();
    let people_id = f.people_id.clone();
    let dir = synthetic_teams_dir();
    let (sender, receiver) = channel();
    draft.stage = Stage::Forwarding(receiver);
    std::thread::spawn(move || {
        let mut accepted = Vec::new();
        let result = (|| {
            if !people.is_empty() {
                let target = match &existing {
                    Some(id) => id.clone(),
                    None => client::create_chat(&session, &people, dir.as_deref())?,
                };
                existing = Some(target.clone());
                chats.push((target, people_id));
            }
            for (target, client_id) in chats {
                forward::send(&session, &source, &message, &target, &client_id, &note, dir.as_deref())?;
                accepted.push(target);
            }
            Ok::<_, String>(())
        })();
        let _ = sender.send(Outcome { existing, accepted, error: result.err() });
    });
    tx.instant();
}

pub(super) fn finish(s: &mut App, tx: &mut Tx, outcome: Outcome) {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let Some(draft) = &mut slot.new_chat else { return };
    let Some(f) = &mut draft.forward else { return };
    if !outcome.accepted.is_empty() {
        slot.lanes.sidebar.force();
        if slot.selected_chat.as_ref().is_some_and(|id| outcome.accepted.contains(id)) {
            slot.lanes.messages.force();
        }
    }
    if let Some(error) = outcome.error {
        draft.existing = outcome.existing;
        f.chats.retain(|(id, _)| !outcome.accepted.contains(id));
        f.choices.retain(|(id, _)| !outcome.accepted.contains(id));
        draft.stage = Stage::Error(if outcome.accepted.is_empty() { error } else {
            format!("Forwarded to {}. {error} Only remaining chats are selected.", outcome.accepted.len())
        });
        return;
    }
    draft.stage = Stage::Idle;
    close_new_chat(s, tx);
    crate::status_toast::succeed(s, "Message forwarded", "");
}
