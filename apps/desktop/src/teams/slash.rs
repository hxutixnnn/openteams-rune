use rune::{El, Key, KeyEvent, Tx, col, row, text};
use session_view::composer::ComposerHost as _;

use super::{CAPTION, TEAMS, composer::active_session_id};
use crate::App;
use crate::palette::Pal;

#[derive(Default)]
pub(super) struct State {
    query: String,
    index: usize,
    dismissed: bool,
}

#[derive(Clone, Copy)]
enum Action {
    NewChat,
    Search,
    Settings,
    Presence(&'static str),
}

#[derive(Clone, Copy)]
struct Command {
    name: &'static str,
    description: opencode_i18n::Key,
    action: Action,
}

const COMMANDS: &[Command] = &[
    Command { name: "new-chat", description: opencode_i18n::key!("rune.teams.slashNewChat"), action: Action::NewChat },
    Command { name: "search", description: opencode_i18n::key!("rune.teams.slashSearch"), action: Action::Search },
    Command { name: "settings", description: opencode_i18n::key!("rune.teams.slashSettings"), action: Action::Settings },
    Command { name: "available", description: opencode_i18n::key!("rune.teams.slashAvailable"), action: Action::Presence("Available") },
    Command { name: "busy", description: opencode_i18n::key!("rune.teams.slashBusy"), action: Action::Presence("Busy") },
    Command { name: "dnd", description: opencode_i18n::key!("rune.teams.slashDnd"), action: Action::Presence("DoNotDisturb") },
    Command { name: "brb", description: opencode_i18n::key!("rune.teams.slashBrb"), action: Action::Presence("BeRightBack") },
    Command { name: "away", description: opencode_i18n::key!("rune.teams.slashAway"), action: Action::Presence("Away") },
    Command { name: "offline", description: opencode_i18n::key!("rune.teams.slashOffline"), action: Action::Presence("Offline") },
];

fn draft_query(s: &App) -> Option<String> {
    if !super::enabled() || active_session_id(s).is_none() {
        return None;
    }
    let slot = s.kernel.slots.get(&TEAMS);
    if slot.editing.is_some() || slot.formatting.form.is_some() {
        return None;
    }
    let rest = s.composer.text.strip_prefix('/')?;
    if rest.contains(['\n', '\r']) || rest.find(char::is_whitespace).is_some() {
        return None;
    }
    Some(rest.to_string())
}

fn query(s: &App) -> Option<String> {
    if !s.composer.focused || s.composer.is_composing() {
        return None;
    }
    draft_query(s)
}

pub(crate) fn active(s: &App) -> bool {
    query(s).is_some()
}

pub(crate) fn sync(s: &mut App) {
    let current = draft_query(s);
    let next = current.clone().unwrap_or_default();
    let slot = s.kernel.slots.get_mut(&TEAMS);
    if current.is_none() || slot.slash.query != next {
        slot.slash.index = 0;
        slot.slash.dismissed = false;
    }
    slot.slash.query = next;
}

fn candidates(query: &str) -> Vec<&'static Command> {
    let needle = query.to_ascii_lowercase();
    COMMANDS.iter().filter(|command| command.name.to_ascii_lowercase().starts_with(&needle)).collect()
}

fn dismissed(s: &App, query: &str) -> bool {
    let state = &s.kernel.slots.get(&TEAMS).slash;
    state.dismissed && state.query == query
}

fn plain(ev: &KeyEvent) -> bool {
    !ev.mods.cmd && !ev.mods.ctrl && !ev.mods.alt && !ev.mods.shift
}

fn clear(s: &mut App, tx: &mut Tx) {
    let sid = active_session_id(s).map(str::to_owned);
    {
        let slot = s.kernel.slots.get_mut(&TEAMS);
        if let Some(sid) = sid {
            slot.drafts.remove(&sid);
        }
        slot.slash = State::default();
    }
    super::formatting::restore(s);
    s.composer_on_change(tx);
}

fn run(s: &mut App, tx: &mut Tx, command: &Command) {
    clear(s, tx);
    match command.action {
        Action::NewChat => super::new_chat::open_new_chat(s, tx),
        Action::Search => { super::composer::open_search_shortcut(s, tx); }
        Action::Settings => {
            s.open_settings();
            tx.instant();
        }
        Action::Presence(availability) => super::own_status::set_availability(s, tx, availability),
    }
}

pub(super) fn key(s: &mut App, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(query) = query(s) else { return false };
    sync(s);
    let rows = candidates(&query);
    if rows.is_empty() {
        return false;
    }
    match ev.key {
        Key::Down if plain(ev) => {
            let state = &mut s.kernel.slots.get_mut(&TEAMS).slash;
            state.dismissed = false;
            state.index = (state.index + 1) % rows.len();
            tx.instant();
            true
        }
        Key::Up if plain(ev) => {
            let state = &mut s.kernel.slots.get_mut(&TEAMS).slash;
            state.dismissed = false;
            state.index = if state.index == 0 { rows.len() - 1 } else { state.index - 1 };
            tx.instant();
            true
        }
        Key::Enter | Key::Tab if plain(ev) => {
            if dismissed(s, &query) {
                return false;
            }
            let command = {
                let state = &s.kernel.slots.get(&TEAMS).slash;
                *rows[state.index.min(rows.len() - 1)]
            };
            run(s, tx, &command);
            true
        }
        Key::Escape if plain(ev) => {
            s.kernel.slots.get_mut(&TEAMS).slash.dismissed = true;
            tx.instant();
            true
        }
        _ => false,
    }
}

pub(super) fn submit(s: &mut App, tx: &mut Tx) -> bool {
    let Some(query) = draft_query(s) else { return false };
    sync(s);
    if dismissed(s, &query) {
        return false;
    }
    let Some(command) = COMMANDS.iter().find(|command| command.name.eq_ignore_ascii_case(&query)) else {
        return false;
    };
    let command = *command;
    run(s, tx, &command);
    true
}

pub(super) fn popover(s: &App, p: &Pal) -> Option<El> {
    let query = query(s)?;
    if dismissed(s, &query) {
        return None;
    }
    let rows = candidates(&query);
    if rows.is_empty() {
        return None;
    }
    let state = &s.kernel.slots.get(&TEAMS).slash;
    let selected = if state.query == query { state.index.min(rows.len() - 1) } else { 0 };
    let mut list = col()
        .key("teams-slash-popover")
        .w_full()
        .gap(2.0)
        .px(4.0)
        .py(4.0)
        .radius(6.0)
        .fill(p.layer1);
    for (index, command) in rows.into_iter().enumerate() {
        let active = index == selected;
        let command = *command;
        list = list.child(
            row()
                .key(format!("teams-slash-{}", command.name))
                .role("button")
                .label(format!("/{}", command.name))
                .help(opencode_i18n::I18N.text(command.description))
                .w_full()
                .center_y()
                .gap(8.0)
                .px(8.0)
                .py(5.0)
                .radius(4.0)
                .fill(if active { p.hover } else { rune::Color::TRANSPARENT })
                .hover(p.hover)
                .on_press(move |s: &mut App, tx: &mut Tx| run(s, tx, &command))
                .child(text(format!("/{}", command.name)).font(CAPTION).color(p.text))
                .child(text(opencode_i18n::I18N.text(command.description)).font(CAPTION).color(p.muted).grow(1.0).shrink().truncate()),
        );
    }
    Some(list)
}
