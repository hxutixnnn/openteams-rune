//! The Inbox's right-click menus: the list's own (where Working sessions go) and a card's
//! (`inbox.tsx:930-945`).

use super::*;
use crate::popup::{self, Item, Menu};

/// The list's menu: where Working sessions go (`sidebar.inbox.working.placement`).
pub(super) fn open_list_menu(s: &mut App, at: rune::PointerPress, tx: &mut Tx) {
    let placed = s.kernel.slots.get(&crate::restore::RESTORE).inbox.working_placement;
    let option = |at: WorkingPlacement, label: &str| Item::new(at.name(), label).radio(placed == at);
    let places = Menu::new(t!("sidebar.inbox.working.placement"))
        .item(option(WorkingPlacement::Shelf, t!("sidebar.inbox.working.shelf")))
        .item(option(WorkingPlacement::Inline, t!("sidebar.inbox.working.inline")));
    let menu = Menu::new(t!("settings.general.row.interfaceMode.inbox")).submenu("working", t!("sidebar.inbox.working.placement"), places);
    tx.instant();
    popup::open(s, menu, at, tx, |s: &mut App, picked, tx| {
        let at = match picked {
            Some("shelf") => WorkingPlacement::Shelf,
            Some("inline") => WorkingPlacement::Inline,
            _ => return,
        };
        tx.instant();
        s.place_inbox_working(at);
    });
}

/// A card's right-click menu: Pin (or Unpin), Rename, Export…, the read mark, Archive (or
/// Unarchive), then Delete…, each on the card's server.
pub(super) fn open_menu(s: &mut App, key: &str, archived: bool, at: rune::PointerPress, tx: &mut Tx) {
    crate::session_menu::hydrate(s);
    let (server, id) = s.inbox_target(key);
    let group = crate::teams::enabled() && crate::teams::can_manage_group(s, &id);
    let pin = PinRef::new(server.clone(), id.clone());
    let teams = crate::teams::enabled();
    let pinned = if teams { crate::teams::is_chat_pinned(s, &id) } else { pins::state(s).doc.is_pinned(&pin) };
    let target = crate::session_menu::Target::on(&server, &id, crate::session_menu::Spot::Row);
    let read = crate::servers::runtime::with_server(s, &server, |s| crate::session_menu::lines(s, &target).into_iter().find_map(|line| match line {
        crate::session_menu::Line::Item(i) if matches!(i.id, "read" | "unread") => Some(Item::new(i.id, i.title)),
        _ => None,
    })).flatten();
    // `inbox.tsx:930-945` (opencode#66576, opencode#67748): Rename, Regenerate title, Pin/Unpin, Mark read/unread, ---, Copy >, Export..., ---, Archive/Unarchive, Delete...
    let regenerating = s.kernel.slots.get(&crate::session_menu::MENUS).generating(&server, &id);
    let subagent = crate::servers::runtime::with_server(s, &server, |s| s.session(&id).is_some_and(|i| i.parent.is_some())).unwrap_or(false);
    let copy_sub = crate::servers::runtime::with_server(s, &server, |s| crate::session_menu::copy::submenu(s, &server, &id)).flatten();
    let mut menu = Menu::new(t!("command.category.session"))
        .item(Item::new("rename", t!("common.rename")).enabled(!regenerating))
        .item(Item::new("regenerate-title", t!("common.regenerateTitle")).enabled(!subagent && !regenerating))
        .item(Item::new("pin", if pinned { t!("sidebar.recent.unpin") } else { t!("sidebar.recent.pin") }))
        .items(read)
        .separator();
    if let Some(crate::session_menu::Line::Sub { id: sub_id, title, menu: sub }) = copy_sub {
        menu = menu.submenu(sub_id, title, sub);
    }
    if teams {
        if pinned {
            if crate::teams::neighbor(s, &id, true).is_some() { menu = menu.item(Item::new("move-up", t!("sidebar.recent.moveUp"))); }
            if crate::teams::neighbor(s, &id, false).is_some() { menu = menu.item(Item::new("move-down", t!("sidebar.recent.moveDown"))); }
        }
        if let Some(sections) = crate::teams::section_menu(s, &id) {
            menu = menu.submenu("move-section", t!("rune.teams.moveToSection"), sections);
        }
        menu = menu.item(Item::new("mute-chat", if crate::teams::is_chat_muted(s, &id) { t!("sidebar.recent.unmute") } else { t!("sidebar.recent.mute") }));
        menu = menu.item(Item::new("hide-chat", t!("rune.teams.hideChat")));
        menu = menu.item(Item::new("popout-chat", t!("rune.teams.popOutChat")));
        menu = menu.item(Item::new("delete-chat", t!("rune.teams.deleteChat")));
    }
    if group { menu = menu.item(Item::new("leave-chat", t!("rune.teams.leaveChat"))); }
    let menu = menu
        .item(Item::new("export", format!("{}\u{2026}", t!("common.export"))).enabled(!s.exporting(&server, &id)))
        .separator()
        .item(if archived { Item::new("unarchive", t!("sidebar.inbox.unarchive")) } else { Item::new("archive", t!("common.archive")) })
        .item(Item::new("delete", format!("{}…", t!("common.delete"))));
    let key = key.to_owned();
    tx.instant();
    popup::open(s, menu, at, tx, move |s: &mut App, picked, tx| {
        tx.instant();
        match picked {
            Some("pin") if teams => crate::teams::toggle_chat_pin(s, &id),
            Some("mute-chat") if teams => crate::teams::toggle_chat_mute(s, &id),
            Some("hide-chat") if teams => crate::teams::hide_chat(s, &id),
            Some("popout-chat") if teams => { crate::windows::pop_out_chat(s, &id); }
            Some("delete-chat") if teams => crate::teams::delete_chat(s, &id, tx),
            Some("move-up") if teams => crate::teams::move_chat(s, &id, true),
            Some("move-down") if teams => crate::teams::move_chat(s, &id, false),
            Some(action) if teams && action.starts_with("section:") => {
                let destination = action.strip_prefix("section:").filter(|id| !id.is_empty()).map(str::to_owned);
                crate::teams::move_chat_to_section(s, &id, destination, tx);
            }
            // Pins are shared with the other sidebar layouts (`usePins`).
            Some("pin") => pins::update(s, |doc| if pinned { doc.unpin(&pin) } else { doc.pin(pin) }),
            Some("rename") if group => crate::teams::rename_group(s, &id, tx),
            Some("leave-chat") if group => crate::teams::leave_group(s, &id, tx),
            Some("rename") => s.open_rename_dialog(&target),
            Some(action @ ("regenerate-title" | "export" | "read" | "unread")) => crate::session_menu::run(s, &target, action, tx),
            Some(action) if action.starts_with("copy:") => crate::session_menu::run(s, &target, action, tx),
            Some("archive") => s.on_inbox_row(&key, |s, id| s.archive_session(id, tx)),
            Some("unarchive") => s.on_inbox_row(&key, |s, id| s.unarchive_session(id)),
            Some("delete") => {
                let (server, id) = s.inbox_target(&key);
                s.ask_delete_on(&server, &id);
            }
            _ => {}
        }
    });
}
