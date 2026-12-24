use std::collections::HashMap;

use rune::{Block, El, TextEdit, Tx, col, text, text_input};
use serde_json::Value;

use super::{BODY, CAPTION, TEAMS, composer::active_session_id};
use crate::App;
use crate::palette::Pal;

mod toolbar;
pub(crate) use toolbar::{button, panel, rows, shortcut};

#[derive(Clone, Default)]
pub(super) struct Draft {
    pub edit: TextEdit,
    pub languages: Vec<String>,
    pub paragraph: bool,
}

#[derive(Clone, Default)]
pub(super) struct TableDraft {
    pub html: String,
    pub rows: usize,
    pub cols: usize,
}

#[derive(Default)]
pub(super) struct State {
    pub languages: Vec<String>,
    pub paragraph: bool,
    pub edited: HashMap<String, String>,
    pub inflight: Option<String>,
    pub form: Option<toolbar::Form>,
    pub table: Option<TableDraft>,
    pub table_form: Option<toolbar::TableForm>,
    expanded: bool,
}

pub(crate) fn table_present(s: &App) -> bool {
    s.kernel.slots.get(&TEAMS).formatting.table.is_some()
}

pub(crate) fn expanded(s: &App) -> bool {
    s.kernel.slots.get(&TEAMS).formatting.expanded
}

pub(super) fn reset(s: &mut App) {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    slot.drafts.clear();
    slot.formatting = State::default();
    slot.previews = Default::default();
    slot.edited_text.clear();
    slot.active_draft_session = None;
    slot.editing = None;
    slot.reply_to = None;
    s.composer.clear();
}

pub(super) fn restore(s: &mut App) {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    slot.previews.edit = None;
    let draft = slot.active_draft_session.as_ref().and_then(|id| slot.drafts.get(id)).cloned().unwrap_or_default();
    slot.formatting.languages = draft.languages;
    slot.formatting.paragraph = draft.paragraph;
    slot.formatting.form = None;
    slot.formatting.table = None;
    slot.formatting.table_form = None;
    let focused = s.composer.focused;
    *s.composer = draft.edit.rich().with_return_inserts_newline(slot.formatting.expanded);
    s.composer.focused = focused;
}

fn languages(html: &str) -> Vec<String> {
    html.split("<pre").skip(1).map(|tag| {
        tag.split('>').next().and_then(|attrs| attrs.split_once("language-"))
            .map(|(_, lang)| lang.split([' ', '"', '\'']).next().unwrap_or(""))
            .and_then(toolbar::language).unwrap_or("plaintext").to_owned()
    }).collect()
}

pub(crate) fn normalize_code_language(language: &str) -> Option<String> {
    if language.trim().is_empty() { None } else { toolbar::language(language).map(str::to_owned) }
}

pub(super) fn start_edit(s: &mut App, tx: &mut Tx, sid: &str, id: &str) {
    if active_session_id(s) != Some(sid) { return; }
    super::sync_draft(s);
    let meta = &s.fixture_run.fixture["teams"]["messages"][id];
    if meta["gifs"].as_array().is_some_and(|items| !items.is_empty()) {
        return crate::status_toast::say(s, "Cannot edit a message with a GIF", "");
    }
    let Some(mid) = meta["messageId"].as_str() else { return };
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let source = if slot.edited_text.contains_key(id) {
        slot.formatting.edited.get(id).map(String::as_str)
    } else {
        meta["sourceHtml"].as_str()
    };
    let mut edit = match source {
        Some(value) => TextEdit::from_html(value),
        None => TextEdit::new(slot.edited_text.get(id).map(String::as_str)
            .unwrap_or_else(|| meta["preview"].as_str().unwrap_or_default())).rich(),
    };
    slot.formatting.languages = source.map(languages).unwrap_or_default();
    slot.formatting.paragraph = source.is_some_and(rich_message);
    slot.formatting.form = None;
    slot.formatting.table = None;
    slot.formatting.table_form = None;
    slot.formatting.expanded = false;
    slot.previews.edit = slot.previews.edited.get(id).cloned().unwrap_or_else(||
        serde_json::from_value(meta["previewCard"].clone()).ok()).map(super::previews::Draft::existing);
    slot.reply_to = None;
    slot.editing = Some((sid.to_owned(), mid.to_owned(), edit.text.clone(), meta["arrival"].as_str().unwrap_or_default().to_owned()));
    edit.set_caret(edit.text.len());
    *s.composer = edit;
    tx.focus("prompt", false);
    tx.instant();
}

pub(super) fn html(edit: &TextEdit, state: &State) -> Option<String> {
    if !state.paragraph && edit.marks().is_empty() && edit.blocks().iter().all(|b| *b == Block::Paragraph) && state.table.is_none() {
        return None;
    }
    let raw = edit.to_html()
        .replace("<em>", "<i>").replace("</em>", "</i>")
        .replace("<blockquote>", "<blockquote><p>").replace("</blockquote>", "</p></blockquote>")
        .replace("</p></blockquote><blockquote><p>", "</p><p>")
        .replace("<code>", r#"<code class="skipProofing" spellcheck="false">"#);
    let mut result = String::with_capacity(raw.len());
    let mut rest = raw.as_str();
    let mut tags = state.languages.iter();
    while let Some((before, block)) = rest.split_once("<pre") {
        let (_, body) = block.split_once("<code ")?;
        let (_, code) = body.split_once('>')?;
        let (code, after) = code.split_once("</code></pre>")?;
        let lang = tags.next().map_or("plaintext", String::as_str);
        result.push_str(before);
        result.push_str(&format!(r#"<p itemType="http://schema.skype.com/CodeBlockEditor"><pre class="language-{lang} skipProofing" spellcheck="false"><code>{code}</code></pre></p>"#));
        rest = after;
    }
    result.push_str(rest);
    if let Some(table) = &state.table {
        if edit.text.trim().is_empty() && edit.marks().is_empty() && edit.blocks().iter().all(|b| *b == Block::Paragraph) {
            return Some(table.html.clone());
        }
        result.push_str(&table.html);
    }
    Some(result)
}

pub(super) fn rich_message(html: &str) -> bool {
    !html.contains("<img") && !html.contains("schema.skype.com/Reply") && !html.contains("schema.skype.com/Forward")
        && ["<strong>", "<i>", "<em>", "<u>", "<s>", "<code", "<pre", "<ul", "<ol", "<blockquote>", "<h1", "<h2", "<h3", "<a href="]
            .iter().any(|tag| html.contains(tag))
}

pub(super) fn render(s: &App, p: &Pal, id: &str, meta: &Value, edited: bool) -> Option<El> {
    let slot = s.kernel.slots.get(&TEAMS);
    let html = if edited {
        slot.formatting.edited.get(id)?.as_str()
    } else {
        meta["sourceHtml"].as_str().filter(|html| rich_message(html))?
    };
    let edit = TextEdit::from_html(html);
    let mut body = text_input(&edit, BODY).read_only(true).role("text").key(format!("teams-rich-body-{id}"))
        .color(p.text).wrap().w_full()
        .on_link(|_: &mut App, url, tx| {
            if toolbar::safe_url(url) { crate::open_in::open_external(tx, url); }
        });
    if html.contains("<pre") {
        body = col().w_full().padding(8.0).gap(5.0).radius(6.0).fill(p.layer1)
            .child(text(languages(html).join(" · ")).font(CAPTION).color(p.muted)).child(body);
    }
    Some(body)
}
