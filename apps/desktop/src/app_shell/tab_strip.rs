use rune::tok;
use rune::{El, row};
use rune_kit::shell::{TabItem, TabItemStatus, TabOrientation, TabOverflow, TabStrip};
use rune_kit::Kit;

use crate::{State, chat_avatar_el, effective_unread, select_chat};

pub(crate) fn top_tab_bar(s: &State, t: &tok::Theme, k: &Kit) -> El {
    let strip = TabStrip::new("shell-tabs", TabOrientation::Horizontal)
        .label("Chats")
        .fill(t.bg)
        .overflow(TabOverflow::HORIZONTAL_DEFAULT)
        .active(s.selected.as_deref())
        .tabs(s.chats.iter().map(|c| {
            let mut item = TabItem::new(c.id.clone(), c.title.clone())
                .closable(false)
                .avatar(chat_avatar_el(c, &s.own_id, &s.own_name, 16.0, k, &s.images));
            if effective_unread(s, c) && !c.muted {
                item = item.status(Some(TabItemStatus::Unread));
            }
            item
        }))
        .on_select(|st: &mut State, id, _tx| select_chat(st, id))
        .build(k)
        .key("top-tabs-strip")
        .w_full();
    row()
        .key("top-tab-bar")
        .role("toolbar")
        .label("Chats")
        .w_full()
        .h(44.0)
        .pl(88.0)
        .pr(8.0)
        .center_y()
        .child(strip)
}
