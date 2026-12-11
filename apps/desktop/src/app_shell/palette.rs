use rune::tok::{self, type_};
use rune::{Color, El, col, el, row, text};
use rune_kit::{Kit, TextInput};

use crate::{PaletteEntry, State, activate_palette_entry, effective_unread, palette_entry_label, palette_items};

pub(crate) fn palette_overlay(s: &State, width: f32, t: &tok::Theme, k: &Kit) -> Vec<El> {
    if !s.palette_open {
        return Vec::new();
    }
    let items = palette_items(s);
    let active = if items.is_empty() { 0 } else { s.palette_index.min(items.len() - 1) };
    let x = ((width - 560.0) / 2.0).max(8.0);
    let scrim = el()
        .key("palette-scrim")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .fill(k.c.scrim)
        .on_press(|st: &mut State| {
            st.palette_open = false;
        });
    let mut panel = col()
        .key("palette-panel")
        .absolute(x, 96.0)
        .w(560.0)
        .radius(12.0)
        .fill(t.bg)
        .px(8.0)
        .py(8.0)
        .gap(4.0)
        .role("dialog")
        .label("Search chats, people, and commands")
        .child(
            TextInput::new(&s.palette_edit)
                .placeholder("Search chats, people, commands…")
                .on_edit(|st: &mut State| &mut st.palette_edit)
                .build(k)
                .key("palette-input")
                .w_full(),
        );
    if items.is_empty() {
        panel = panel.child(
            el()
                .h(36.0)
                .px(8.0)
                .center_y()
                .child(text("No matches.").font(type_::BODY).color(t.text_secondary)),
        );
    }
    for (i, entry) in items.iter().enumerate() {
        let label = palette_entry_label(s, entry);
        let detail = match entry {
            PaletteEntry::Chat(id) => s
                .chats
                .iter()
                .find(|c| &c.id == id)
                .map(|c| {
                    let parts: Vec<String> = [
                        if effective_unread(s, c) { "Unread".to_string() } else { String::new() },
                        c.preview.clone(),
                    ]
                    .into_iter()
                    .filter(|p| !p.is_empty())
                    .collect();
                    parts.join(" · ")
                })
                .unwrap_or_default(),
            PaletteEntry::Command(_, _) => "Command".to_string(),
        };
        let row_el = row()
            .key(format!("palette-row-{i}"))
            .h(36.0)
            .w_full()
            .px(8.0)
            .gap(8.0)
            .center_y()
            .radius(6.0)
            .fill(if i == active { t.press } else { Color::TRANSPARENT })
            .hover(t.hover)
            .role("button")
            .label(label.clone())
            .on_press(move |st: &mut State| {
                let items = palette_items(st);
                if let Some(entry) = items.get(i).cloned() {
                    activate_palette_entry(st, entry);
                }
            })
            .child(text(label).font(type_::BODY).color(t.text).truncate())
            .child(text(detail).font(type_::BODY).color(t.text_secondary).truncate());
        panel = panel.child(row_el);
    }
    panel = panel.child(
        el()
            .h(24.0)
            .px(8.0)
            .center_y()
            .child(text("↑↓ choose · Enter open · Esc close").font(type_::BODY).color(t.text_secondary)),
    );
    vec![scrim, panel]
}
