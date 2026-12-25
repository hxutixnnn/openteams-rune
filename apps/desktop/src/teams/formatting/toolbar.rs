use opencode_i18n::t;
use rune::{Block, El, Key, KeyEvent, Mark, TextEdit, Tx, col, row, text};
use rune_kit::TextInput;
use session_view::composer::ComposerHost;

use crate::App;
use crate::palette::Pal;
use crate::teams::{BODY_MED, CAPTION, TEAMS, composer::active_session_id, reply_banner};

#[derive(Clone, Copy, PartialEq)]
enum Action {
    Bold, Italic, Underline, Strike, Bullet, Numbered, Quote, Heading(u8), Paragraph, Link, Code, CodeBlock, Table,
}

use Action::*;

const COMMANDS: &[(Action, &str, &str, &str, &str)] = &[
    (Bold, "bold", "B", "Bold", "⌘B"),
    (Italic, "italic", "I", "Italic", "⌘I"),
    (Underline, "underline", "U", "Underline", "⌘U"),
    (Strike, "strike", "S", "Strikethrough", "⌃⌘X"),
    (Bullet, "bullets", "• List", "Bulleted list", "⇧⌘8"),
    (Numbered, "numbered", "1. List", "Numbered list", "⇧⌘7"),
    (Quote, "quote", "Quote", "Quote", "⌥⌘4"),
    (Heading(1), "h1", "H1", "Heading 1", "⌥⌘1"),
    (Heading(2), "h2", "H2", "Heading 2", "⌥⌘2"),
    (Heading(3), "h3", "H3", "Heading 3", "⌥⌘3"),
    (Paragraph, "paragraph", "¶", "Paragraph", "⌥⌘P"),
    (Link, "link", "Link", "Insert link", "⌘K"),
    (Code, "inline-code", "</>", "Inline code", "⇧⌘C"),
    (CodeBlock, "code-block", "Code block", "Code block", "⇧⌘B"),
    (Table, "table", "Table", "Insert table", ""),
];

impl Action {
    fn mark(self) -> Option<Mark> {
        Some(match self {
            Bold => Mark::Bold,
            Italic => Mark::Italic,
            Underline => Mark::Underline,
            Strike => Mark::Strike,
            Code => Mark::Code,
            _ => return None,
        })
    }

    fn block(self) -> Option<Block> {
        Some(match self {
            Bullet => Block::Bullet(0),
            Numbered => Block::Numbered(0),
            Quote => Block::Quote,
            Heading(level) => Block::Heading(level),
            Paragraph => Block::Paragraph,
            CodeBlock => Block::Code,
            _ => return None,
        })
    }
}

pub(crate) struct Form {
    label: Option<TextEdit>,
    value: TextEdit,
    range: (usize, usize),
    error: Option<&'static str>,
}

pub(crate) struct TableForm {
    rows: TextEdit,
    cols: TextEdit,
    error: Option<&'static str>,
}

pub(super) fn language(name: &str) -> Option<&'static str> {
    let name = name.trim().to_lowercase();
    match name.as_str() {
        "" | "text" | "txt" | "plain text" => Some("plaintext"),
        "js" => Some("javascript"),
        "ts" => Some("typescript"),
        "py" => Some("python"),
        "c++" => Some("cpp"),
        "c#" => Some("csharp"),
        "shell" | "sh" => Some("bash"),
        "objective-c" => Some("objectivec"),
        "vb.net" => Some("vbnet"),
        _ => "plaintext bash c cpp csharp css dart dockerFile dos go graphql html http java javascript json jsp jsx kotlin kql latex lisp markdown objectivec octave perl php powershell python r ruby rust scala scss sql swift typescript vbnet vbscript verilog vhdl xml yaml"
            .split_whitespace().find(|slug| slug.eq_ignore_ascii_case(&name)),
    }
}

pub(super) fn safe_url(url: &str) -> bool {
    teams_core::client::preview::web_url(url).is_some()
}

fn focus(s: &mut App, tx: &mut Tx) {
    s.composer.focused = true;
    s.composer_on_change(tx);
    tx.focus("prompt", false);
    tx.instant();
}

fn expand(s: &mut App, tx: &mut Tx) {
    let state = &mut s.kernel.slots.get_mut(&TEAMS).formatting;
    state.form = None;
    state.expanded = !state.expanded;
    s.composer.set_return_inserts_newline(state.expanded);
    focus(s, tx);
}

fn code_index(edit: &TextEdit) -> usize {
    let line = edit.line_of_byte(edit.range().0);
    let blocks = edit.blocks();
    (0..line.min(blocks.len())).filter(|&i| blocks[i] == Block::Code && blocks.get(i+1) != Some(&Block::Code)).count()
}

fn apply(s: &mut App, tx: &mut Tx, action: Action) {
    let current = active_session_id(s).map(str::to_owned);
    let slot = s.kernel.slots.get_mut(&TEAMS);
    if slot.active_draft_session != current { return; }
    let state = &mut slot.formatting;
    state.form = None;
    state.table_form = None;
    if action == Table {
        state.table_form = Some(TableForm { rows: TextEdit::new("2"), cols: TextEdit::new("2"), error: None });
        tx.focus("format-table-rows", false);
        tx.instant();
        return;
    }
    if action == Link || action == CodeBlock {
        let range = s.composer.range();
        let label = (action == Link).then(|| TextEdit::new(&s.composer.text[range.0..range.1]));
        let value = if action == Link {
            s.composer.active_link().unwrap_or_default()
        } else if s.composer.active_block() == Block::Code {
            state.languages.get(code_index(&s.composer)).map(String::as_str).unwrap_or_default()
        } else { "" };
        state.form = Some(Form { label, value: TextEdit::new(value), range, error: None });
        tx.focus(if action == Link && range.0 == range.1 { "format-link-label" } else { "format-value" }, false);
        tx.instant();
        return;
    }
    if let Some(mark) = action.mark() {
        s.composer.toggle_mark(mark);
    } else if let Some(block) = action.block() {
        state.paragraph = block == Block::Paragraph;
        if s.composer.active_block() == Block::Code {
            let index = code_index(&s.composer);
            if index < state.languages.len() { state.languages.remove(index); }
        }
        s.composer.toggle_block(block);
    }
    focus(s, tx);
}

fn confirm_table(s: &mut App, tx: &mut Tx) {
    let current = active_session_id(s).map(str::to_owned);
    let slot = s.kernel.slots.get_mut(&TEAMS);
    if current != slot.active_draft_session { return; }
    let state = &mut slot.formatting;
    let Some(form) = &mut state.table_form else { return };
    let rows = match form.rows.text.trim().parse::<usize>() {
        Ok(value) if (1..=10).contains(&value) => value,
        _ => {
            form.error = Some("Choose 1 to 10 rows.");
            return;
        }
    };
    let cols = match form.cols.text.trim().parse::<usize>() {
        Ok(value) if (1..=8).contains(&value) => value,
        _ => {
            form.error = Some("Choose 1 to 8 columns.");
            return;
        }
    };
    let mut html = String::from("<table><tr>");
    for col in 1..=cols {
        html.push_str(&format!("<th>Column {col}</th>"));
    }
    html.push_str("</tr>");
    for _ in 0..rows {
        html.push_str("<tr>");
        for _ in 0..cols {
            html.push_str("<td>Cell</td>");
        }
        html.push_str("</tr>");
    }
    html.push_str("</table>");
    state.table = Some(super::TableDraft { html, rows, cols });
    state.table_form = None;
    focus(s, tx);
}

fn confirm(s: &mut App, tx: &mut Tx) {
    let current = active_session_id(s).map(str::to_owned);
    let slot = s.kernel.slots.get_mut(&TEAMS);
    if current != slot.active_draft_session { return; }
    let state = &mut slot.formatting;
    let Some(form) = &mut state.form else { return };
    let value = form.value.text.trim();
    let (a, b) = form.range;
    if s.composer.text.get(a..b).is_none() {
        form.error = Some("Select the text again.");
        return;
    }
    s.composer.set_selection(a, b);
    if let Some(label) = &form.label {
        if !safe_url(value) || label.text.trim().is_empty() {
            form.error = Some("Enter link text and an http:// or https:// address.");
            return;
        }
        if s.composer.text[a..b] != label.text {
            s.composer.insert(&label.text);
            s.composer.set_selection(a, a + label.text.len());
        }
        s.composer.set_link(Some(value));
        s.composer.set_caret(a + label.text.len());
    } else {
        let Some(lang) = language(value) else {
            form.error = Some("Choose a Teams language or leave blank for plain text.");
            return;
        };
        let index = code_index(&s.composer);
        if index > state.languages.len() { state.languages.resize(index, "plaintext".into()); }
        if s.composer.active_block() == Block::Code && index < state.languages.len() {
            state.languages[index] = lang.to_owned();
        } else {
            state.languages.insert(index, lang.to_owned());
        }
        s.composer.set_block(Block::Code);
    }
    state.form = None;
    focus(s, tx);
}

pub(crate) fn shortcut(s: &mut App, ev: &KeyEvent, ch: Option<char>, tx: &mut Tx) -> bool {
    if s.kernel.slots.get(&TEAMS).formatting.form.is_some() || s.kernel.slots.get(&TEAMS).formatting.table_form.is_some() {
        if ev.key == Key::Escape {
            let state = &mut s.kernel.slots.get_mut(&TEAMS).formatting;
            state.form = None;
            state.table_form = None;
            focus(s, tx);
            return true;
        }
        return false;
    }
    if !s.composer.focused || s.composer.is_composing() || active_session_id(s).is_none() { return false; }
    let m = ev.mods;
    let cmd = m.cmd || matches!(ev.key, Key::Command(_));
    if !cmd && !m.ctrl { return false; }
    let Some(key) = tx.key_base().or(ch) else { return false };
    let action = match (key, m.shift, m.alt) {
        ('x', false, _) if m.ctrl && (m.logo || m.alt) => Strike,
        ('x', true, false) => { expand(s, tx); return true; }
        ('b', false, false) => Bold,
        ('i', false, false) => Italic,
        ('u', false, false) => Underline,
        ('k', false, false) => Link,
        ('c', true, _) => Code,
        ('b', true, _) => CodeBlock,
        ('7' | '&', true, false) => Numbered,
        ('8' | '*', true, false) => Bullet,
        ('1', false, true) => Heading(1),
        ('2', false, true) => Heading(2),
        ('3', false, true) => Heading(3),
        ('4', false, true) => Quote,
        ('p', false, true) => Paragraph,
        _ => return false,
    };
    apply(s, tx, action);
    true
}

fn action_label(action: Action) -> String {
    match action {
        Bold => t!("rune.teams.formatBold").to_owned(),
        Italic => t!("rune.teams.formatItalic").to_owned(),
        Underline => t!("rune.teams.formatUnderline").to_owned(),
        Strike => t!("rune.teams.formatStrike").to_owned(),
        Bullet => t!("rune.teams.formatBullets").to_owned(),
        Numbered => t!("rune.teams.formatNumbered").to_owned(),
        Quote => t!("rune.teams.formatQuote").to_owned(),
        Heading(level) => t!("rune.teams.formatHeading", level = level),
        Paragraph => t!("rune.teams.formatParagraph").to_owned(),
        Link => t!("rune.teams.formatLink").to_owned(),
        Code => t!("rune.teams.formatInlineCode").to_owned(),
        CodeBlock => t!("rune.teams.formatCodeBlock").to_owned(),
        Table => t!("rune.teams.formatTable").to_owned(),
    }
}

pub(crate) fn rows() -> Vec<(String, &'static str)> {
    COMMANDS.iter().map(|(action, _, _, _, keys)| (action_label(*action), *keys)).collect()
}

pub(crate) fn button(p: &Pal) -> El {
    row().key("teams-format").role("button").label(t!("rune.teams.expandCompose")).help(t!("rune.teams.expandComposeHelp"))
        .radius(6.0).hover(p.hover).center().h(28.0).px(7.0)
        .child(text("Aa").font(BODY_MED).color(p.text)).on_press(expand)
}

pub(crate) fn panel(s: &App, p: &Pal) -> Option<El> {
    let state = &s.kernel.slots.get(&TEAMS).formatting;
    let mut banner = reply_banner(s, p);
    if let Some(scheduled) = crate::teams::schedule::panel(s, p) {
        banner = Some(col().w_full().gap(5.0).child(scheduled).children(banner));
    }
    if let Some(mark) = crate::teams::importance::compose_mark(s, p) {
        banner = Some(col().w_full().gap(5.0).children(banner).child(mark));
    }
    if let Some(card) = crate::teams::previews::compose(s, p) {
        banner = Some(col().w_full().gap(5.0).children(banner).child(card));
    }
    if !state.expanded && state.form.is_none() && state.table_form.is_none() && state.table.is_none() { return banner; }
    let mut panel = col().key("format-panel").w_full().gap(5.0).children(banner);
    if let Some(table) = &state.table {
        panel = panel.child(row().key("format-table-chip").w_full().center_y().gap(6.0).px(8.0).h(28.0).radius(5.0).fill(p.layer1)
            .child(text(format!("Table {}×{}", table.rows, table.cols)).font(CAPTION).color(p.text).grow(1.0))
            .child(row().key("format-table-remove").role("button").label(t!("rune.teams.removeTable")).px(6.0).py(2.0).radius(4.0).hover(p.hover)
                .child(text(t!("rune.teams.remove")).font(CAPTION).color(p.muted))
                .on_press(|s: &mut App, tx: &mut Tx| {
                    s.kernel.slots.get_mut(&TEAMS).formatting.table = None;
                    focus(s, tx);
                })));
    }
    if let Some(form) = &state.table_form {
        let kit = opencode_ui::palette::kit(p);
        let fields = row().w_full().gap(6.0).center_y()
            .child(TextInput::new(&form.rows).width(None).label(t!("rune.teams.rows")).placeholder(t!("rune.teams.rows"))
                .on_edit_opt(|s: &mut App| Some(&mut s.kernel.slots.get_mut(&TEAMS).formatting.table_form.as_mut()?.rows))
                .build(&kit).key("format-table-rows").w(0.0).grow(1.0))
            .child(TextInput::new(&form.cols).width(None).label(t!("rune.teams.columns")).placeholder(t!("rune.teams.columns"))
                .on_edit_opt(|s: &mut App| Some(&mut s.kernel.slots.get_mut(&TEAMS).formatting.table_form.as_mut()?.cols))
                .build(&kit).key("format-table-cols").w(0.0).grow(1.0))
            .child(row().key("format-table-cancel").role("button").label(t!("common.cancel")).px(8.0).h(28.0).center()
                .child(text(t!("common.cancel")).font(CAPTION).color(p.muted)).on_press(|s: &mut App, tx: &mut Tx| {
                    s.kernel.slots.get_mut(&TEAMS).formatting.table_form = None;
                    focus(s, tx);
                }))
            .child(row().key("format-table-apply").role("button").label(t!("rune.teams.formatTable")).px(10.0).h(28.0).center().radius(6.0)
                .fill(p.info.alpha(0.18)).hover(p.hover).child(text(t!("rune.teams.insert")).font(BODY_MED).color(p.text)).on_press(confirm_table));
        panel = panel.child(fields);
        if let Some(error) = form.error { panel = panel.child(text(error).font(CAPTION).color(p.danger)); }
    } else if let Some(form) = &state.form {
        let kit = opencode_ui::palette::kit(p);
        let link = form.label.is_some();
        let mut fields = row().w_full().gap(6.0).center_y();
        if let Some(label) = &form.label {
            fields = fields.child(TextInput::new(label).width(None).label(t!("rune.teams.textToDisplay")).placeholder(t!("rune.teams.textToDisplay"))
                .on_edit_opt(|s: &mut App| s.kernel.slots.get_mut(&TEAMS).formatting.form.as_mut()?.label.as_mut())
                .build(&kit).key("format-link-label").w(0.0).grow(1.0));
        }
        let prompt = if link { t!("rune.teams.addressPrompt") } else { t!("rune.teams.languagePrompt") };
        fields = fields.child(TextInput::new(&form.value).width(None).label(prompt).placeholder(prompt)
            .on_edit_opt(|s: &mut App| Some(&mut s.kernel.slots.get_mut(&TEAMS).formatting.form.as_mut()?.value))
            .on_submit(confirm).build(&kit).key("format-value").w(0.0).grow(1.5))
            .child(row().key("format-cancel").role("button").label(t!("common.cancel")).px(8.0).h(28.0).center()
                .child(text(t!("common.cancel")).font(CAPTION).color(p.muted)).on_press(|s: &mut App, tx: &mut Tx| {
                    s.kernel.slots.get_mut(&TEAMS).formatting.form = None;
                    focus(s, tx);
                }))
            .child(row().key("format-apply").role("button").label(t!("rune.teams.insert")).px(10.0).h(28.0).center().radius(6.0)
                .fill(p.info.alpha(0.18)).hover(p.hover).child(text(t!("rune.teams.insert")).font(BODY_MED).color(p.text)).on_press(confirm));
        panel = panel.child(fields);
        if let Some(error) = form.error { panel = panel.child(text(error).font(CAPTION).color(p.danger)); }
    } else if state.expanded {
        let mut bar = row().w_full().wrap().gap(3.0);
        for &(action, id, title, label, keys) in COMMANDS {
            let active = action.mark().is_some_and(|mark| s.composer.has_mark(&mark))
                || action.block() == Some(s.composer.active_block()) || (action == Link && s.composer.active_link().is_some());
            let label = action_label(action);
            let mut control = row().key(format!("format-{id}")).role("button").label(label.clone()).help(format!("{label} ({keys})"))
                .center().px(8.0).min_w(28.0).h(28.0).radius(5.0).hover(p.hover);
            if active { control = control.fill(p.info.alpha(0.18)); }
            let mut icon = text(title).font(BODY_MED).color(if active { p.info } else { p.text });
            if action == Strike { icon = icon.strike(0, 1, None); }
            bar = bar.child(control.child(icon).on_press(move |s: &mut App, tx: &mut Tx| apply(s, tx, action)));
        }
        panel = panel.child(bar);
    }
    Some(panel)
}
