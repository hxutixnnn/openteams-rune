use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

use opencode_i18n::t;
use rune::{El, TextEdit, Tx, el, row, text};
use teams_core::domain::Folder;
use teams_core::lanes::FolderChange;

use super::{BODY_MED, CAPTION, TEAMS, TeamsUpdate, fixture::fixture_from_cache, lanes::synthetic_teams_dir};
use crate::App;
use crate::palette::Pal;
use crate::popup::{self, Item, Menu};

#[derive(Default)]
pub(super) struct State {
    write: Option<Receiver<Result<(), String>>>,
    edit: Option<Edit>,
}

struct Edit {
    folder_id: Option<String>,
    name: TextEdit,
}

pub(super) fn writing(slot: &super::TeamsSlot) -> bool {
    slot.sections.write.is_some()
}

pub(crate) fn section_folders(s: &App) -> Vec<Folder> {
    serde_json::from_value::<Vec<Folder>>(s.fixture_run.fixture["teams"]["folders"].clone())
        .unwrap_or_default()
        .into_iter()
        .filter(|folder| {
            !folder.is_deleted
                && !folder.id.is_empty()
                && !folder.name.is_empty()
                && (folder.folder_type == "UserCreated" || folder.folder_type.is_empty())
        })
        .collect()
}

pub(crate) fn folder_id_for_session(s: &App, session_id: &str) -> Option<String> {
    let chat = s.kernel.slots.get(&TEAMS).chat_by_session.get(session_id)?.clone();
    section_folders(s)
        .into_iter()
        .find(|folder| folder.chat_ids.contains(&chat))
        .map(|folder| folder.id)
}

fn custom_folder_id_for_session(s: &App, session_id: &str) -> Option<String> {
    let current = folder_id_for_session(s, session_id)?;
    section_folders(s).into_iter().any(|folder| folder.id == current).then_some(current)
}

fn anchor(folder_id: &str) -> String {
    format!("teams-section-header-{folder_id}")
}

pub(crate) fn section_header(s: &App, p: &Pal, folder_id: &str) -> El {
    let name = section_folders(s)
        .into_iter()
        .find(|folder| folder.id == folder_id)
        .map(|folder| folder.name)
        .unwrap_or_default();
    let id = folder_id.to_owned();
    row()
        .key(anchor(folder_id))
        .role("button")
        .label(name.clone())
        .h(24.0)
        .w_full()
        .px(8.0)
        .gap(6.0)
        .center_y()
        .radius(6.0)
        .hover(p.hover)
        .on_secondary_press(move |s: &mut App, at: rune::PointerPress, tx: &mut Tx| {
            open_section_menu(s, &id, at, tx);
        })
        .child(text(name).font(BODY_MED).color(p.muted).grow(1.0).shrink().truncate())
        .child(text("•••").font(CAPTION).color(p.muted))
}

pub(crate) fn new_section_button(p: &Pal) -> El {
    row()
        .key("teams-new-section")
        .role("button")
        .label(t!("rune.teams.newSection"))
        .px(7.0)
        .py(3.0)
        .radius(6.0)
        .fill(p.layer1)
        .hover(p.hover)
        .on_press(|s: &mut App, tx: &mut Tx| open_editor(s, None, "teams-new-section".to_owned(), tx))
        .child(text("+").font(BODY_MED).color(p.text))
}

pub(crate) fn section_menu(s: &App, session_id: &str) -> Option<Menu> {
    if super::controls::is_chat_pinned(s, session_id) {
        return None;
    }
    let current = custom_folder_id_for_session(s, session_id);
    let mut count = 0;
    let mut menu = Menu::new(t!("rune.teams.moveToSection"));
    for folder in section_folders(s) {
        if current.as_ref() == Some(&folder.id) {
            continue;
        }
        menu = menu.item(Item::new(format!("section:{}", folder.id), folder.name));
        count += 1;
    }
    if current.is_some() {
        menu = menu.item(Item::new("section:", t!("rune.teams.noSection")));
        count += 1;
    }
    (count > 0).then_some(menu)
}

pub(crate) fn move_chat_to_section(s: &mut App, session_id: &str, destination: Option<String>, tx: &mut Tx) {
    let from = custom_folder_id_for_session(s, session_id);
    let Some(chat_id) = s.kernel.slots.get(&TEAMS).chat_by_session.get(session_id).cloned() else {
        return;
    };
    start(s, FolderChange::Move { chat_id, from_folder_id: from, to_folder_id: destination }, tx);
}

fn open_section_menu(s: &mut App, folder_id: &str, at: rune::PointerPress, tx: &mut Tx) {
    let id = folder_id.to_owned();
    let menu = Menu::new(t!("rune.teams.section"))
        .item(Item::new("rename-section", t!("rune.teams.renameSection")))
        .item(Item::new("delete-section", t!("rune.teams.deleteSection")));
    tx.instant();
    popup::open(s, menu, at, tx, move |s: &mut App, picked, tx| {
        match picked {
            Some("rename-section") => open_editor(s, Some(id.clone()), anchor(&id), tx),
            Some("delete-section") => start(s, FolderChange::Delete { folder_id: id.clone() }, tx),
            _ => {}
        }
    });
}

fn open_editor(s: &mut App, folder_id: Option<String>, anchor: String, tx: &mut Tx) {
    let initial = folder_id
        .as_deref()
        .and_then(|id| section_folders(s).into_iter().find(|folder| folder.id == id))
        .map(|folder| folder.name)
        .unwrap_or_default();
    let mut name = TextEdit::default();
    name.replace_text(&initial);
    s.kernel.slots.get_mut(&TEAMS).sections.edit = Some(Edit { folder_id: folder_id.clone(), name });
    let rows_id = folder_id.clone();
    let pick_id = folder_id.clone();
    tx.instant();
    popup::open_with_field(
        s,
        t!("rune.teams.sectionName"),
        &initial,
        |_: &App, _: &Pal| el(),
        |s: &mut App, value: &str, tx: &mut Tx| {
            if let Some(edit) = &mut s.kernel.slots.get_mut(&TEAMS).sections.edit {
                edit.name.replace_text(value);
            }
            tx.instant();
        },
        |_: &mut App, _: &str, _: &mut Tx| {},
        move |_: &App| {
            let mut menu = Menu::new(t!("rune.teams.section")).item(Item::new("save-section", t!("common.save")));
            if rows_id.is_some() {
                menu = menu.item(Item::new("delete-section", t!("rune.teams.deleteSection")));
            }
            menu
        },
        anchor,
        tx,
        move |s: &mut App, picked, tx: &mut Tx| {
            match picked {
                Some("save-section") => submit_edit(s, tx),
                Some("delete-section") => {
                    s.kernel.slots.get_mut(&TEAMS).sections.edit = None;
                    if let Some(folder_id) = pick_id {
                        start(s, FolderChange::Delete { folder_id }, tx);
                    }
                }
                _ => s.kernel.slots.get_mut(&TEAMS).sections.edit = None,
            }
        },
    );
}

fn submit_edit(s: &mut App, tx: &mut Tx) {
    let Some(edit) = s.kernel.slots.get_mut(&TEAMS).sections.edit.take() else {
        return;
    };
    let name = edit.name.text.trim().to_owned();
    if name.is_empty() {
        crate::status_toast::fail(s, "Section name is empty.", "");
        return;
    }
    let change = match edit.folder_id {
        Some(folder_id) => FolderChange::Rename { folder_id, name },
        None => FolderChange::Create { name, chat_id: None, from_folder_id: None },
    };
    start(s, change, tx);
}

fn start(s: &mut App, change: FolderChange, tx: &mut Tx) {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let (Some(session), Some(cache), Some(updates)) = (slot.session.clone(), slot.cache.clone(), slot.tx.clone()) else {
        return;
    };
    if slot.sections.write.is_some() {
        crate::status_toast::fail(s, "Wait for the previous section change to finish.", "");
        return;
    }
    if slot.lanes.sidebar.is_running() {
        crate::status_toast::fail(s, "Wait for the chat list refresh to finish.", "");
        return;
    }
    let dir = synthetic_teams_dir();
    let (send, rx) = channel();
    slot.sections.write = Some(rx);
    std::thread::spawn(move || {
        let result = teams_core::lanes::update_folder(&session, &cache, &change, dir.as_deref());
        if result.is_ok()
            && let Some((json, _)) = fixture_from_cache(&cache, Some(&session), None)
        {
            let _ = updates.send(TeamsUpdate {
                lane: Some(super::LaneKind::Sidebar),
                catalog: true,
                json,
                ..Default::default()
            });
        }
        let _ = send.send(result);
    });
    tx.instant();
}

pub(super) fn poll(s: &mut App, tx: &mut Tx) -> bool {
    let result = {
        let slot = s.kernel.slots.get_mut(&TEAMS);
        let Some(rx) = slot.sections.write.as_ref() else {
            return false;
        };
        match rx.try_recv() {
            Ok(result) => Some(result),
            Err(TryRecvError::Empty) => {
                tx.wake_after(Duration::from_millis(40));
                return false;
            }
            Err(TryRecvError::Disconnected) => Some(Err("Section change stopped".to_string())),
        }
    };
    let slot = s.kernel.slots.get_mut(&TEAMS);
    slot.sections.write = None;
    match result {
        Some(Ok(())) => {
            slot.unread_version = slot.unread_version.wrapping_add(1);
            slot.reaction_version = slot.reaction_version.wrapping_add(1);
            true
        }
        Some(Err(error)) => {
            crate::status_toast::fail(s, "Teams did not confirm the section change.", &error);
            true
        }
        None => false,
    }
}
