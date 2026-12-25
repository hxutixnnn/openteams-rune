use opencode_i18n::t;
use rune::{El, KeyEvent, col, row, text};

use super::{BODY_MED, CAPTION, enabled, util::slug};
use crate::App;
use crate::palette::Pal;

#[derive(Clone, Copy)]
pub(crate) enum Action {
    Search,
    FocusCompose,
    ReactLatest,
    ReplyLatest,
}

pub(crate) fn action(ev: &KeyEvent, ch: Option<char>) -> Option<Action> {
    let primary = matches!(ev.key, rune::Key::Command(_)) || ev.mods.cmd || ev.mods.ctrl;
    if primary && !ev.mods.alt && !ev.mods.shift && ch == Some('f') {
        return Some(Action::Search);
    }
    if primary && !ev.mods.alt && !ev.mods.shift && ch == Some('r') {
        return Some(Action::FocusCompose);
    }
    if primary && ev.mods.alt && !ev.mods.shift && ch == Some('r') {
        return Some(Action::ReactLatest);
    }
    if (primary && ev.mods.shift && !ev.mods.alt && ch == Some('r'))
        || (ev.mods.alt && !ev.mods.cmd && !ev.mods.ctrl && ch == Some('r'))
    {
        return Some(Action::ReplyLatest);
    }
    None
}

fn rows() -> Vec<(String, &'static str)> {
    vec![
        (t!("rune.teams.shortcutStartChat").to_owned(), "⌘T / Ctrl+T; ⌘N / Ctrl+N"),
        (t!("rune.teams.shortcutFind").to_owned(), "⌘F / Ctrl+F"),
        (t!("rune.teams.shortcutCompose").to_owned(), "⌘R / Ctrl+R"),
        (t!("rune.teams.shortcutExpand").to_owned(), "⇧⌘X / Ctrl+Shift+X"),
        (t!("rune.teams.shortcutReply").to_owned(), "⌥R / Alt+R; ⇧⌘R / Ctrl+Shift+R"),
        (t!("rune.teams.shortcutReact").to_owned(), "⌥⌘R / Ctrl+Alt+R"),
        (t!("rune.teams.shortcutEdit").to_owned(), "↑"),
        (t!("rune.teams.shortcutCancel").to_owned(), "Escape"),
    ]
}

pub(crate) fn settings_section(_s: &App, p: &Pal, query: &str) -> Option<El> {
    if !enabled() {
        return None;
    }
    let needle = query.trim().to_ascii_lowercase();
    let mut all = rows();
    all.extend(super::formatting::rows());
    let rows: Vec<_> = all
        .into_iter()
        .filter(|(label, keys)| {
            needle.is_empty()
                || label.to_ascii_lowercase().contains(&needle)
                || keys.to_ascii_lowercase().contains(&needle)
        })
        .collect();
    if rows.is_empty() {
        return None;
    }
    let mut card = col()
        .key("settings-shortcuts-teams")
        .w_full()
        .padding(20.0)
        .gap(12.0)
        .radius(6.0)
        .fill(p.layer1);
    for (label, keys) in rows {
        card = card.child(
            row()
                .key(format!("setting-shortcut-teams-{}", slug(&label)))
                .w_full()
                .center_y()
                .gap(16.0)
                .child(text(label).font(BODY_MED).color(p.text).grow(1.0).shrink().truncate())
                .child(text(keys).font(CAPTION).color(p.muted)),
        );
    }
    Some(
        col()
            .key("settings-shortcuts-teams-section")
            .w_full()
            .gap(16.0)
            .child(text("Teams").font(BODY_MED).color(p.text))
            .child(card),
    )
}
