use opencode_i18n::t;
use rune::{El, Tx, col, el, row, text};
use rune_kit::ScrollBar;

use crate::App;
use crate::palette::Pal;

use super::{BODY, BODY_MED, CAPTION, TEAMS, add_people, can_manage_group, leave_group, remove_person, rename_group};

fn person_row(s: &App, p: &Pal, name: &str, person: Option<&str>) -> El {
    row()
        .key(format!("teams-person-{name}"))
        .w_full()
        .h(36.0)
        .px(10.0)
        .gap(10.0)
        .center_y()
        .child(super::profile_card::avatar_button(s, p, person, name, 28.0).key(format!("teams-person-avatar-{name}")))
        .child(text(name.to_string()).font(BODY).color(p.text).grow(1.0).shrink().truncate())
}

fn line_row(p: &Pal, key: &str, label: &str) -> El {
    row()
        .key(key.to_string())
        .w_full()
        .min_h(32.0)
        .px(10.0)
        .py(6.0)
        .center_y()
        .child(text(label.to_string()).font(BODY).color(p.text).grow(1.0).shrink().truncate())
}

fn action(p: &Pal, key: &str, label: &str) -> El {
    row().key(key.to_owned()).role("button").label(label.to_owned()).h(28.0).px(8.0)
        .center().radius(6.0).fill(p.layer1).hover(p.hover).child(text(label.to_owned()).font(CAPTION).color(p.text))
}

pub fn header_rename_group(s: &App, p: &Pal, sid: &str) -> Option<El> {
    if !can_manage_group(s, sid) { return None; }
    let sid = sid.to_owned();
    Some(action(p, "teams-group-rename", t!("common.rename")).on_press(move |s: &mut App, tx: &mut Tx| rename_group(s, &sid, tx)))
}

pub fn inspector(s: &App, p: &Pal, session_id: &str) -> El {
    let arg_tab = crate::arg("--teams-inspector-tab").unwrap_or_default();
    let slot_tab = s.kernel.slots.get(&TEAMS).inspector_tab.clone();
    let tab = if !arg_tab.is_empty() {
        arg_tab
    } else if slot_tab.is_empty() {
        "people".to_string()
    } else {
        slot_tab
    };
    let tab_button = |key: &'static str, label: &'static str, value: &'static str| {
        let active = tab == value;
        row()
            .key(format!("teams-inspector-tab-{key}"))
            .role("tab").label(label).w(0.0).radius(6.0)
            .fill(if active { p.bg_base } else { p.layer1 }).hover(if active { p.bg_base } else { p.hover })
            .grow(1.0)
            .h(34.0)
            .center()
            .on_press(move |s: &mut App, _tx: &mut Tx| {
                s.kernel.slots.get_mut(&TEAMS).inspector_tab = value.to_string();
            })
            .child(
                text(label)
                    .font(BODY_MED)
                    .color(if active { p.text } else { p.muted }),
            )
    };
    let ext = s.fixture_run.fixture["teams"]["chats"][session_id].clone();
    let mut content: Vec<El> = Vec::new();
    let slot = s.kernel.slots.get(&TEAMS);
    let query_state = &slot.search_query;
    let query_text = query_state.text.trim();
    let needle = query_text.to_ascii_lowercase();
    if tab == "search" {
        let k = &opencode_ui::palette::kit(p);
        let mut search = rune_kit::TextInput::new(query_state)
            .placeholder(t!("rune.teams.searchAcrossTeams"))
            .label(t!("settings.search.placeholder"))
            .spellcheck(false)
            .width(None)
            .height(28.0)
            .plain();
        if !query_state.text.is_empty() {
            search = search.clear_button().on_action(|s: &mut App, tx: &mut Tx| {
                let slot = s.kernel.slots.get_mut(&TEAMS);
                super::search::reset(slot);
                slot.search_query.focused = true;
                tx.instant();
            });
        }
        let search_el = search
            .on_edit(|s: &mut App| &mut s.kernel.slots.get_mut(&TEAMS).search_query)
            .on_change(super::search::changed)
            .build(k)
            .key("teams-search-input")
            .radius(6.0)
            .fill(p.layer1);
        content.push(
            row()
                .w_full()
                .px(10.0)
                .pt(10.0)
                .pb(4.0)
                .gap(6.0)
                .center_y()
                .child(search_el.grow(1.0).shrink())
                .children((!query_text.is_empty()).then(|| {
                    row()
                        .key("teams-search-clear")
                        .role("button")
                        .label(t!("rune.teams.clearSearch"))
                        .px(6.0)
                        .py(4.0)
                        .radius(4.0)
                        .hover(p.hover)
                        .on_press(|s: &mut App, tx: &mut Tx| {
                            super::search::reset(s.kernel.slots.get_mut(&TEAMS));
                            tx.instant();
                        })
                        .child(text(t!("common.clear")).font(CAPTION).color(p.muted))
                })),
        );

        let matching_chats: Vec<(String, String)> = s
            .sessions
            .iter()
            .filter(|info| needle.is_empty() || info.title.to_ascii_lowercase().contains(&needle))
            .take(14)
            .map(|info| (info.id.to_string(), info.title.to_string()))
            .collect();
        content.push(
            text(t!("rune.teams.chatsCount", count = matching_chats.len()))
                .font(CAPTION)
                .color(p.faint)
                .px(10.0)
                .pt(8.0)
                .pb(2.0),
        );
        if matching_chats.is_empty() {
            content.push(line_row(p, "teams-search-chats-empty", t!("rune.teams.noMatchingChats")));
        } else {
            for (sid, title) in matching_chats {
                let target = sid.clone();
                content.push(
                    row()
                        .key(format!("teams-search-chat-{sid}"))
                        .role("button")
                        .label(format!("Open chat {title}"))
                        .w_full()
                        .min_h(32.0)
                        .px(10.0)
                        .py(6.0)
                        .radius(4.0)
                        .hover(p.hover)
                        .center_y()
                        .on_press(move |s: &mut App, tx: &mut Tx| {
                            s.open_mentioned(&target, tx);
                        })
                        .child(text(title).font(BODY).color(p.text).grow(1.0).shrink().truncate()),
                );
            }
        }
    }

    if tab == "search" && super::search::active(slot) {
        let chats = content.split_off(1);
        content.push(col().w_full().grow(1.0).shrink().min_h(0.0)
            .child(super::search::view(s, p)).children(chats).scroll_bar_hover("teams-search-results"));
    } else if tab == "search" {
        let matching_people: Vec<String> = ext["people"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str().map(str::to_string))
            .filter(|name| needle.is_empty() || name.to_ascii_lowercase().contains(&needle))
            .collect();
        content.push(
            text(t!("rune.teams.peopleCount", count = matching_people.len()))
                .font(CAPTION)
                .color(p.faint)
                .px(10.0)
                .pt(8.0)
                .pb(2.0),
        );
        if matching_people.is_empty() {
            content.push(line_row(p, "teams-search-people-empty", t!("rune.teams.noMatchingPeople")));
        } else {
            for (idx, name) in matching_people.iter().enumerate() {
                content.push(line_row(p, &format!("teams-search-person-{idx}"), name));
            }
        }

        let matching_msgs: Vec<(String, String)> = ext["messages"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|m| {
                let mid = m["id"].as_str()?.to_string();
                let clean = m["text"].as_str().unwrap_or("").trim().to_string();
                if clean.is_empty() {
                    return None;
                }
                if !needle.is_empty() && !clean.to_ascii_lowercase().contains(&needle) {
                    return None;
                }
                Some((mid, clean))
            })
            .take(12)
            .collect();
        content.push(
            text(t!("rune.teams.messagesCount", count = matching_msgs.len()))
                .font(CAPTION)
                .color(p.faint)
                .px(10.0)
                .pt(8.0)
                .pb(2.0),
        );
        if matching_msgs.is_empty() {
            content.push(line_row(p, "teams-search-messages-empty", t!("rune.teams.noMatchingMessages")));
        } else {
            for (mid, snippet) in matching_msgs {
                let target_mid = mid.clone();
                content.push(
                    row()
                        .key(format!("teams-search-msg-{mid}"))
                        .role("button")
                        .label(format!("Jump to message {snippet}"))
                        .w_full()
                        .min_h(32.0)
                        .px(10.0)
                        .py(6.0)
                        .radius(4.0)
                        .hover(p.hover)
                        .center_y()
                        .on_press(move |s: &mut App, tx: &mut Tx| {
                            let slot = s.kernel.slots.get_mut(&TEAMS);
                            slot.highlighted_message = Some(target_mid.clone());
                            slot.reaction_version = slot.reaction_version.wrapping_add(1);
                            tx.instant();
                        })
                        .child(text(snippet).font(BODY).color(p.text).grow(1.0).shrink().truncate()),
                );
            }
        }
    } else if tab == "shared" {
        let from_slot = s
            .kernel
            .slots
            .untracked(&TEAMS)
            .shared_lines
            .get(session_id)
            .cloned();
        let shared_rows: Vec<(String, String, String, Option<String>)> = ext["shared"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|item| {
                let title = item["title"].as_str().unwrap_or("").trim().to_string();
                if title.is_empty() {
                    return None;
                }
                let badge = item["ext"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| item["kind"].as_str().unwrap_or("FILE").to_ascii_uppercase());
                let by = item["by"].as_str().unwrap_or("");
                let host = item["host"].as_str().unwrap_or("");
                let sub = match (by.is_empty(), host.is_empty()) {
                    (false, false) => format!("{by} · {host}"),
                    (false, true) => by.to_string(),
                    (true, false) => host.to_string(),
                    (true, true) => String::new(),
                };
                let mid = item["messageId"].as_str().filter(|s| !s.is_empty()).map(str::to_string);
                Some((badge, title, sub, mid))
            })
            .collect();
        content.push(
            text(t!("rune.teams.sharedInChat", count = shared_rows.len()))
                .font(CAPTION)
                .color(p.faint)
                .px(10.0)
                .pt(10.0)
                .pb(2.0),
        );
        if !shared_rows.is_empty() {
            for (idx, (badge, title, sub, mid)) in shared_rows.into_iter().enumerate() {
                let target_mid = mid.clone();
                let mut item_row = row()
                    .key(format!("teams-shared-{idx}"))
                    .role("button")
                    .label(format!("Jump to shared {title}"))
                    .w_full()
                    .min_h(36.0)
                    .px(10.0)
                    .py(6.0)
                    .gap(8.0)
                    .radius(4.0)
                    .hover(p.hover)
                    .center_y()
                    .child(
                        row()
                            .px(6.0)
                            .py(2.0)
                            .radius(4.0)
                            .fill(p.info.alpha(0.16))
                            .child(text(badge).font(CAPTION).color(p.info)),
                    )
                    .child(
                        col()
                            .grow(1.0)
                            .shrink()
                            .gap(2.0)
                            .child(text(title).font(BODY).color(p.text).truncate())
                            .children((!sub.is_empty()).then(|| text(sub).font(CAPTION).color(p.muted).truncate())),
                    );
                if let Some(m) = target_mid {
                    item_row = item_row.on_press(move |s: &mut App, tx: &mut Tx| {
                        let slot = s.kernel.slots.get_mut(&TEAMS);
                        slot.highlighted_message = Some(m.clone());
                        slot.reaction_version = slot.reaction_version.wrapping_add(1);
                        tx.instant();
                    });
                }
                content.push(item_row);
            }
        } else if let Some(lines) = from_slot.filter(|l| !l.is_empty()) {
            for (idx, line) in lines.iter().enumerate() {
                content.push(line_row(p, &format!("teams-shared-{idx}"), line));
            }
        } else {
            content.push(line_row(p, "teams-shared-empty", t!("rune.teams.noSharedItems")));
        }
    } else {
        let group = can_manage_group(s, session_id);
        let direct = slot.chat_by_session.get(session_id).is_some_and(|id| id.ends_with("@unq.gbl.spaces"))
            && ext["chatType"].as_str().is_some_and(|kind| kind.eq_ignore_ascii_case("chat"));
        if slot.session.is_some() && (group || direct) {
            let sid = session_id.to_owned();
            content.push(row().w_full().px(8.0).pt(10.0)
                .child(action(p, "teams-group-add", t!("rune.teams.addPeople")).w_full()
                    .on_press(move |s: &mut App, tx: &mut Tx| add_people(s, &sid, tx))));
        }
        content.push(
            text(t!("rune.teams.peopleInChat"))
                .font(CAPTION)
                .color(p.faint)
                .px(10.0)
                .pt(10.0)
                .pb(2.0),
        );
        let people: Vec<String> = ext["people"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect();
        if people.is_empty() {
            content.push(line_row(p, "teams-no-members", t!("rune.teams.noMembers")));
        }
        if let Some(peer) = super::own_status::peer(s, session_id) {
            if !peer.note().is_empty() {
                content.push(line_row(p, "teams-peer-note", peer.note()));
            }
            if !peer.out_of_office.is_empty() {
                content.push(line_row(p, "teams-peer-office", &t!("rune.teams.outOfOfficeLine", value = peer.out_of_office)));
            }
        }
        if group && let Some(session) = &slot.session {
            let members: Vec<teams_core::domain::Person> = serde_json::from_value(ext["roster"].clone()).unwrap_or_default();
            for person in members {
                let sid = session_id.to_owned();
                let name = if person.name.is_empty() { &person.id } else { &person.name };
                let mut item = person_row(s, p, name, Some(&person.id));
                if !teams_core::client::group::same_person(&person.id, &session.account_id)
                    && teams_core::client::oid_of(&person.id).is_some() {
                    item = item.child(action(p, &format!("teams-group-remove-{}", person.id), t!("rune.teams.remove"))
                        .label(t!("rune.teams.removeNamedFromChat", name = name))
                        .on_press(move |s: &mut App, tx: &mut Tx| remove_person(s, &sid, tx, person.clone())));
                }
                content.push(item);
            }
            let sid = session_id.to_owned();
            content.push(row().w_full().padding(8.0).child(action(p, "teams-group-leave", t!("rune.teams.leaveChat"))
                .on_press(move |s: &mut App, tx: &mut Tx| leave_group(s, &sid, tx))));
        } else {
            for name in &people {
                content.push(person_row(s, p, name, ext["peopleIds"][name.as_str()].as_str()));
            }
        }
    }
    col()
        .key("teams-inspector")
        .w_full()
        .h_full()
        .radius(10.0).clip_soft(0.0)
        .child(
            row()
                .key("teams-inspector-tabs")
                .w_full()
                .h(48.0)
                .pl(6.0)
                .pr(48.0)
                .center_y()
                .child(row().role("tablist").w_full().gap(2.0).px(3.0).py(3.0).radius(9.0).fill(p.layer1)
                .child(tab_button("people", t!("rune.teams.people"), "people"))
                .child(tab_button("search", t!("settings.search.placeholder"), "search"))
                .child(tab_button("shared", t!("rune.teams.shared"), "shared"))),
        )
        .child(el().key("teams-inspector-rule").w_full().h(1.0).fill(p.border))
        .child(col().key("teams-inspector-body").w_full().grow(1.0).shrink().min_h(0.0).children(content))
}

pub fn account_label(s: &App) -> Option<String> {
    let slot = s.kernel.slots.untracked(&TEAMS);
    slot.session.as_ref().map(|sess| {
        if sess.display_name.is_empty() {
            sess.account_id.clone()
        } else {
            sess.display_name.clone()
        }
    })
}
