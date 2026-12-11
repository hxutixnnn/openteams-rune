use rune::tok::{self, type_};
use rune::{Anim, El, ScrollSpec, SurfaceFit, TextStyle, Tx, col, el, icon, row, text};
use rune_kit::{Kit, ScrollBar, ScrollBarStyle};
use rune_theme_opencode::icons as ic;
use teams_core::{emoji, html};

use crate::{COMPOSER_MAX_H, COMPOSER_RADIUS, PROMPT_STYLE, State, insert_emoji, submit_button_el, submit_composer};

pub(crate) fn composer(s: &State, dark: bool, t: &tok::Theme, k: &Kit) -> El {
    let fill = if dark { k.c.layer_01 } else { k.c.bg_base };
    let mut card = col()
        .key("composer")
        .role("form")
        .w_full()
        .min_h(88.0)
        .corners([COMPOSER_RADIUS; 4])
        .preserve_focus_on_press(true)
        .press_on_down()
        .on_press(|st: &mut State, tx: &mut Tx| {
            if !st.composer_edit.focused {
                let end = st.composer_edit.text.len();
                st.composer_edit.set_selection(end, end);
                st.composer_edit.focused = true;
            }
            tx.focus("prompt", false);
        });
    if let Some(rep) = &s.replying_to {
        let rtext = format!("Replying to {}: {}", rep.sender_name, html::one_line(&html::plain_text(&rep.html)));
        card = card.child(
            row()
                .key("reply-bar")
                .gap(8.0)
                .center_y()
                .w_full()
                .px(16.0)
                .pt(10.0)
                .child(text(rtext).font(type_::BODY).color(t.text_secondary).truncate().grow(1.0))
                .child(
                    row()
                        .key("reply-clear")
                        .role("button")
                        .label("Cancel reply")
                        .size(20.0, 20.0)
                        .center()
                        .radius(4.0)
                        .hover(k.c.hover)
                        .press(k.c.pressed)
                        .hover_motion(Anim::INSTANT, Anim::INSTANT)
                        .focus_ring(2.0, -2.0, k.c.border_focus)
                        .on_press(|st: &mut State| st.replying_to = None)
                        .child(icon(&ic::XMARK_SMALL, 16.0).color(k.c.icon_muted)),
                ),
        );
    }
    let fade = !s.composer_edit.text.is_empty();
    let field = rune::text_input(&s.composer_edit, PROMPT_STYLE)
        .key("prompt")
        .pl(16.0)
        .pr(4.0)
        .pt(16.0)
        .pb(8.0)
        .color(k.c.text_base)
        .w_full()
        .min_h(44.0)
        .animate_edit_layout()
        .placeholder(if s.editing_id.is_some() { "Edit message" } else { "Type a message" }, k.c.text_faint)
        .caret(k.c.text_base, k.c.hover)
        .dir(rune::Direction::Auto)
        .dir_by_paragraph()
        .on_edit(|st: &mut State| &mut st.composer_edit)
        .on_submit(|st: &mut State, tx: &mut Tx| {
            if !tx.key_repeat() {
                submit_composer(st);
            }
        });
    let mut clip = col().key("prompt-clip").w_full();
    if fade {
        clip = clip.clip_fade_linear(0.0, 0.0, 0.0, 8.0);
    }
    let mut vp = col()
        .key("editor-scroll")
        .w_full()
        .max_h(COMPOSER_MAX_H)
        .shrink()
        .scroll(ScrollSpec::default())
        .scroll_fade(rune::ScrollFade::feather(16.0).end_only())
        .scroll_margin(16.0);
    if fade {
        vp = vp.clip_fade_linear(0.0, 16.0, 0.0, 0.0);
    }
    let editor = col()
        .key("editor")
        .w_full()
        .shrink()
        .child(
            vp.child(
                col()
                    .key("editor-pad")
                    .w_full()
                    .pr(8.0)
                    .child(clip.child(field)),
            )
            .scroll_bar_styled(ScrollBarStyle::from_kit(k)),
        );
    let emoji_face = TextStyle::new(16.0, 440.0).lh(20.0);
    let emoji_button = el()
        .key("emoji-button")
        .role("button")
        .label("Insert emoji")
        .expanded(s.emoji_open)
        .size(28.0, 28.0)
        .radius(6.0)
        .center()
        .hover(k.c.hover)
        .press(k.c.pressed)
        .hover_motion(Anim::INSTANT, Anim::INSTANT)
        .focus_ring(2.0, -2.0, k.c.border_focus)
        .on_press(|st: &mut State| st.emoji_open = !st.emoji_open)
        .child(match s.images.get(&emoji::cdn_url("grinningfacewithsmilingeyes")) {
            Some(px) => el().size(18.0, 18.0).pixels_fit(px, SurfaceFit::Fill),
            None => text("😄".to_string()).font(emoji_face),
        });
    let toolbar = row()
        .key("toolbar")
        .h(44.0)
        .px(8.0)
        .gap(2.0)
        .center_y()
        .w_full()
        .child(emoji_button)
        .child(rune::spacer().key("room").h(28.0).min_w(0.0).grow(1.0))
        .child(el().key("submit-slot").size(28.0, 28.0).child(submit_button_el(s, dark, k)));
    card = card.child(editor);
    if s.emoji_open {
        let mut panel_rows: Vec<El> = Vec::new();
        for (row_at, chunk) in emoji::PICKER.chunks(12).enumerate() {
            let mut cells: Vec<El> = Vec::new();
            for (cell_at, entry) in chunk.iter().enumerate() {
                let (pack_key, ch): (&'static str, &'static str) = *entry;
                let url = emoji::cdn_url(pack_key);
                let face = match s.images.get(&url) {
                    Some(px) => el().size(20.0, 20.0).pixels_fit(px, SurfaceFit::Fill),
                    None => el().size(20.0, 20.0).radius(4.0).fill(k.c.hover),
                };
                cells.push(
                    el()
                        .key(format!("emoji-{}-{cell_at}", row_at * 12 + cell_at))
                        .role("button")
                        .label(ch.to_string())
                        .size(28.0, 28.0)
                        .radius(6.0)
                        .center()
                        .hover(k.c.hover)
                        .press(k.c.pressed)
                        .hover_motion(Anim::INSTANT, Anim::INSTANT)
                        .on_press(move |st: &mut State| insert_emoji(st, ch))
                        .child(face),
                );
            }
            panel_rows.push(row().key(format!("emoji-row-{row_at}")).gap(2.0).children(cells));
        }
        card = card.child(
            col()
                .key("emoji-panel")
                .w_full()
                .px(8.0)
                .pt(8.0)
                .child(
                    col()
                        .key("emoji-scroll")
                        .w_full()
                        .max_h(150.0)
                        .gap(2.0)
                        .scroll(ScrollSpec::default())
                        .children(panel_rows)
                        .scroll_bar_styled(ScrollBarStyle::from_kit(k)),
                ),
        );
    }
    card = card.child(toolbar);
    let card = k.elevate(card.fill(fill).clip_soft(0.0), &k.elevation.raised);
    col().key("composer-dock").w_full().center().child(card)
}
