use std::sync::mpsc::channel;

use rune::{El, Tx, col, row, text};
use rune_kit::TextInput;
use teams_core::client::group::{self, Change, History, Outcome, same_person};
use teams_core::domain::{Chat, Person, Session};

use super::{NewChat, Stage, close_new_chat, fixture_from_cache, merge_chat, session_id_for, show, synthetic_teams_dir};
use crate::App;
use crate::palette::Pal;
use crate::teams::{BODY, BODY_MED, CAPTION, TEAMS, active_session_id};

#[derive(Clone, Copy, PartialEq)]
enum Scope { None, Days, All }

enum Action { Rename, Add(Scope), Remove(Person), Leave }

pub(super) struct Draft {
    chat: Chat,
    action: Action,
}

pub fn can_manage_group(s: &App, sid: &str) -> bool {
    let slot = s.kernel.slots.get(&TEAMS);
    slot.session.is_some() && slot.chat_by_session.get(sid).is_some_and(|id| id.ends_with("@thread.v2"))
        && s.fixture_run.fixture["teams"]["chats"][sid]["chatType"].as_str().is_some_and(|v| v.eq_ignore_ascii_case("chat"))
}

pub fn rename_group(s: &mut App, sid: &str, tx: &mut Tx) { open(s, sid, tx, Action::Rename); }
pub fn leave_group(s: &mut App, sid: &str, tx: &mut Tx) { open(s, sid, tx, Action::Leave); }
pub(in crate::teams) fn add_people(s: &mut App, sid: &str, tx: &mut Tx) { open(s, sid, tx, Action::Add(Scope::None)); }
pub(in crate::teams) fn remove_person(s: &mut App, sid: &str, tx: &mut Tx, person: Person) {
    open(s, sid, tx, Action::Remove(person));
}

fn open(s: &mut App, sid: &str, tx: &mut Tx, action: Action) {
    let slot = s.kernel.slots.get(&TEAMS);
    let (Some(id), Some(cache), Some(_)) = (slot.chat_by_session.get(sid), &slot.cache, &slot.session) else { return };
    if slot.new_chat.is_some() { return; }
    let Some(chat) = cache.load_chats().into_iter().find(|c| &c.id == id) else { return };
    if !can_manage_group(s, sid) && !(id.ends_with("@unq.gbl.spaces") && matches!(action, Action::Add(_))) { return; }
    let rename = matches!(action, Action::Rename);
    show(s, tx, NewChat { group: Some(Draft { chat, action }), ..Default::default() });
    if rename { tx.focus("teams-group-name", false); }
}

impl Draft {
    pub fn adding(&self) -> bool { matches!(self.action, Action::Add(_)) }

    pub fn has(&self, id: &str) -> bool {
        self.chat.members.iter().any(|p| same_person(&p.id, id))
    }

    pub fn title(&self) -> &'static str {
        match self.action {
            Action::Rename => "Rename group chat",
            Action::Add(_) => "Add people",
            Action::Remove(_) => "Remove from chat",
            Action::Leave => "Leave chat",
        }
    }

    pub fn confirm(&self) -> &'static str {
        match self.action {
            Action::Rename => "Save",
            Action::Add(_) if self.chat.id.ends_with("@unq.gbl.spaces") => "Start group chat",
            Action::Add(_) => "Add",
            Action::Remove(_) => "Remove",
            Action::Leave => "Leave",
        }
    }

    pub fn ready(&self, draft: &NewChat) -> bool {
        match self.action {
            Action::Rename => !draft.message.text.trim().is_empty() && draft.message.text.trim() != self.chat.title,
            Action::Add(scope) => draft.query.text.trim().is_empty() && !draft.selected.is_empty()
                && (scope != Scope::Days || matches!(draft.message.text.parse::<u16>(), Ok(1..=999))),
            _ => true,
        }
    }

    pub fn fields(&self, p: &Pal, draft: &NewChat) -> El {
        let title = &self.chat.title;
        let input = |label: &'static str, key: &'static str| TextInput::new(&draft.message).width(None).large()
            .label(label).placeholder(label).disabled(draft.creating())
            .on_edit_opt(|s: &mut App| Some(&mut s.kernel.slots.get_mut(&TEAMS).new_chat.as_mut()?.message))
            .on_submit(super::submit).build(&opencode_ui::palette::kit(p)).key(key);
        let hint = |value: String| text(value).font(BODY).color(p.muted).wrap();
        match &self.action {
            Action::Rename => col().w_full().gap(8.0).child(hint(format!("Current name: {title}")))
                .child(input("Type a group name", "teams-group-name")),
            Action::Remove(person) => hint(format!("Remove {} from {title}? They won’t see new messages.", person.name)),
            Action::Leave => hint(format!("Leave {title}? You won’t receive new messages in this chat.")),
            Action::Add(_) if self.chat.id.ends_with("@unq.gbl.spaces") =>
                hint(format!("Start a new group with {title}. Your one-to-one history stays private.")),
            Action::Add(scope) => {
                let mut choices = row().w_full().gap(6.0);
                for (choice, key, label) in [(Scope::None, "none", "No history"), (Scope::Days, "days", "Past days"), (Scope::All, "all", "All history")] {
                    let active = choice == *scope;
                    choices = choices.child(row().key(format!("teams-history-{key}")).role("radio").label(label)
                        .center().h(30.0).radius(6.0).grow(1.0).hover(p.hover)
                        .fill(if active { p.info.alpha(0.18) } else { p.bg_base })
                        .on_press(move |s: &mut App, tx: &mut Tx| {
                            let Some(draft) = &mut s.kernel.slots.get_mut(&TEAMS).new_chat else { return };
                            if draft.creating() { return; }
                            if let Some(group) = &mut draft.group {
                                group.action = Action::Add(choice);
                                if choice == Scope::Days { tx.focus("teams-history-input", false); }
                                tx.instant();
                            }
                        })
                        .child(text(label).font(CAPTION).color(if active { p.info } else { p.text })));
                }
                let mut view = col().w_full().gap(8.0).child(hint(format!("Add to {title}")))
                    .child(text("View chat history").font(BODY_MED).color(p.text)).child(choices);
                if *scope == Scope::Days {
                    view = view.child(input("Number of past days (1–999)", "teams-history-input"));
                }
                view
            }
        }
    }
}

pub(super) fn submit(draft: &mut NewChat, session: Session, tx: &mut Tx) {
    let Some(group) = &draft.group else { return };
    let change = match &group.action {
        Action::Rename => Change::Rename(draft.message.text.trim().to_owned()),
        Action::Remove(person) => Change::Remove(person.clone()),
        Action::Leave => Change::Leave,
        Action::Add(scope) => Change::Add(draft.selected.clone(), match scope {
            Scope::None => History::None,
            Scope::All => History::All,
            Scope::Days => History::Days(draft.message.text.parse().unwrap_or_default()),
        }),
    };
    let chat = group.chat.clone();
    let (sender, receiver) = channel();
    let synthetic = synthetic_teams_dir();
    draft.stage = Stage::Updating(receiver);
    std::thread::spawn(move || {
        let _ = sender.send(group::update(&session, &chat, change, synthetic.as_deref()));
    });
    tx.instant();
}

pub(super) fn finish(s: &mut App, tx: &mut Tx, outcome: Outcome) {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let (Some(draft), Some(cache), Some(session)) = (&mut slot.new_chat, slot.cache.clone(), slot.session.clone()) else { return };
    let Some(group) = &draft.group else { return };
    let id = group.chat.id.clone();
    let sid = session_id_for(&id);
    draft.stage = Stage::Idle;
    if let Outcome::Created(new_id, recipients) = outcome {
        draft.selected = recipients;
        draft.group = None;
        draft.message.replace_text("");
        return super::finish(s, tx, new_id);
    }
    let mut chats = cache.load_chats();
    let Some(chat) = chats.iter_mut().find(|c| c.id == id) else {
        slot.lanes.sidebar.force();
        return close_new_chat(s, tx);
    };
    let left = matches!(outcome, Outcome::Left);
    let label = match outcome {
        Outcome::Renamed(name) => { chat.title = name; "Group renamed" }
        Outcome::Added(people) => {
            for person in people {
                if !chat.members.iter().any(|p| same_person(&p.id, &person.id)) { chat.members.push(person); }
            }
            "People added"
        }
        Outcome::Removed(person) => {
            chat.members.retain(|p| !same_person(&p.id, &person.id));
            "Person removed"
        }
        Outcome::Left => {
            slot.left_chats.insert(sid.clone());
            slot.chat_by_session.remove(&sid);
            chats.retain(|chat| chat.id != id);
            "You left the chat"
        }
        Outcome::Created(..) => unreachable!(),
    };
    slot.unread_version = slot.unread_version.wrapping_add(1);
    slot.history = None;
    slot.generation += 1;
    if slot.selected_chat.as_ref() == Some(&id) && !left { slot.lanes.messages.force(); }
    if cache.save_chats(&chats).is_err() { slot.lanes.sidebar.force(); }
    close_new_chat(s, tx);
    if left {
        let selected = active_session_id(s) == Some(sid.as_str());
        s.sessions.retain(|info| info.id.as_str() != sid);
        s.close_tab(&sid, tx);
        if selected && let Some(other) = chats.first() { s.open(&session_id_for(&other.id), tx); }
    } else if let Some((json, _)) = fixture_from_cache(&cache, Some(&session), Some(&id)) {
        merge_chat(s, &json, Some(&id), true);
    }
    crate::status_toast::succeed(s, label, "");
    tx.instant();
}
