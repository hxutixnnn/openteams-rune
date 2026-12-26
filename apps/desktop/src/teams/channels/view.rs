use super::*;
use crate::teams::{BODY, BODY_MED};
use opencode_ui::widgets;
use rune::Cx;
use rune_kit::TextInput;

pub fn channel_dialog(s: &App, p: &Pal, cx: &Cx<App>) -> Vec<El> {
    let state = &s.kernel.slots.get(&TEAMS).channels;
    if !state.open { return Vec::new(); }
    let channel_id = state.channel_id.clone().unwrap_or_default();
    let team_id = state.team_id.clone().unwrap_or_default();
    let following = state.follow.channels.contains_key(&channel_id);
    let muted = state.follow.muted.contains(&channel_id);
    let tab = if state.tab.is_empty() { "posts" } else { state.tab.as_str() };
    let header = row().w_full().center_y().gap(6.0)
        .child(text(state.channel_name.clone()).key("teams-channel-title").font(BODY_MED).color(p.text).grow(1.0).truncate())
        .child(action(p, "teams-channel-follow", if following { t!("rune.teams.unfollow") } else { t!("rune.teams.follow") }).on_press(toggle_channel_follow))
        .child(action(p, "teams-channel-mute", if muted { t!("sidebar.recent.unmute") } else { t!("sidebar.recent.mute") }).on_press(toggle_channel_mute))
        .child(action(p, "teams-channel-rename", t!("common.rename")).on_press({
            let channel_name = state.channel_name.clone();
            let team_id = team_id.clone();
            let channel_id = channel_id.clone();
            move |s: &mut App, tx: &mut Tx| {
                open_editor(s, EditKind::Rename { team_id: team_id.clone(), channel_id: channel_id.clone() }, &channel_name, "teams-channel-rename".to_string(), tx);
            }
        }))
        .child(action(p, "teams-channel-delete", t!("common.delete")).on_press(|s: &mut App, tx: &mut Tx| open_delete(s, tx)))
        .child(action(p, "teams-channel-close", t!("common.close")).on_press(close_channel));
    let tabs = row().w_full().gap(6.0)
        .child(action(p, "teams-channel-tab-posts", t!("rune.teams.posts")).on_press(|s: &mut App, tx: &mut Tx| {
            s.kernel.slots.get_mut(&TEAMS).channels.tab = "posts".to_string();
            tx.instant();
        }))
        .child(action(p, "teams-channel-tab-files", t!("desktop.dialog.files")).on_press(|s: &mut App, tx: &mut Tx| {
            let slot = s.kernel.slots.get_mut(&TEAMS);
            slot.channels.tab = "files".to_string();
            let needs = !slot.channels.files_loaded && slot.channels.files_task.is_none();
            let team = slot.channels.team_id.clone().unwrap_or_default();
            let channel = slot.channels.channel_id.clone().unwrap_or_default();
            if needs { start_files(s, tx, team, channel); }
            tx.instant();
        }));
    let mut card = widgets::dialog_card(p, widgets::DialogKind::List)
        .key("teams-channel-dialog").label(state.channel_name.clone()).modal_tx(true, close_channel)
        .padding(16.0).gap(10.0).child(header).child(tabs);
    if tab == "files" {
        if state.files_task.is_some() {
            card = card.child(text(t!("rune.teams.loadingFiles")).key("teams-channel-files-loading").font(BODY).color(p.muted));
        } else if state.files.is_empty() {
            card = card.child(text(t!("rune.teams.noChannelFiles")).key("teams-channel-files-empty").font(BODY).color(p.muted));
        } else {
            let mut list = col().w_full().gap(4.0);
            for file in &state.files {
                let name = file.name.clone();
                let url = file.web_url.clone();
                let id = file.id.clone();
                list = list.child(row().key(format!("teams-channel-file-{id}")).role("button").label(format!("Open file {name}"))
                    .w_full().center_y().gap(8.0).padding(8.0).radius(6.0).fill(p.layer1).hover(p.hover)
                    .on_press(move |s: &mut App, tx: &mut Tx| {
                        if teams_core::client::file_preview::is_previewable(&name) && url.starts_with("https://") {
                            crate::teams::file_preview::open(s, tx, name.clone(), url.clone());
                        } else if url.starts_with("https://") {
                            crate::open_in::open_external(tx, &url);
                        }
                    })
                    .child(text(file.name.clone()).font(BODY).color(p.text).grow(1.0).truncate())
                    .child(text(format!("{} B", file.size)).font(CAPTION).color(p.muted)));
            }
            card = card.child(list);
        }
    } else {
        if state.posts_loading {
            card = card.child(text(t!("rune.teams.loadingPosts")).key("teams-channel-posts-loading").font(BODY).color(p.muted));
        } else if let Some(error) = &state.posts_error {
            card = card.child(text(error.clone()).key("teams-channel-posts-error").font(BODY).color(p.danger).wrap());
        } else if state.posts.is_empty() {
            card = card.child(text(t!("rune.teams.noPosts")).key("teams-channel-posts-empty").font(BODY).color(p.muted));
        }
        let mut list = col().w_full().gap(6.0).max_h(360.0).shrink();
        for post in &state.posts {
            let thread_followed = state.follow.threads.contains_key(&follow_key(&channel_id, &post.id));
            let post_id = post.id.clone();
            let sender = if post.sender.is_empty() { t!("rune.teams.someone").to_string() } else { post.sender.clone() };
            let body = preview_of(&post.html);
            let mut post_row = col().key(format!("teams-channel-post-{}", post.id)).w_full().gap(4.0)
                .padding(8.0).radius(6.0).fill(p.layer1);
            if !post.subject.is_empty() || post.announcement {
                post_row = post_row.child(row().key(format!("teams-channel-post-heading-{}", post.id)).w_full().gap(6.0).center_y()
                    .children((!post.subject.is_empty()).then(|| text(post.subject.clone()).key(format!("teams-channel-post-subject-{}", post.id)).font(BODY_MED).color(p.text).grow(1.0).truncate()))
                    .children(post.announcement.then(|| row().key(format!("teams-channel-post-announcement-{}", post.id)).px(6.0).py(1.0).radius(4.0).fill(p.info.alpha(0.16))
                        .child(text(t!("rune.teams.channelAnnouncement")).font(CAPTION).color(p.info)))));
            }
            post_row = post_row.child(text(format!("{sender}: {body}")).font(BODY).color(p.text).wrap())
                .child(row().gap(6.0)
                    .child(action(p, &format!("teams-channel-reply-{}", post.id), t!("rune.teams.reply")).on_press({
                        let post_id = post_id.clone();
                        move |s: &mut App, tx: &mut Tx| {
                            s.kernel.slots.get_mut(&TEAMS).channels.reply_to = Some(post_id.clone());
                            tx.instant();
                        }
                    }))
                    .child(action(p, &format!("teams-channel-follow-thread-{}", post.id), if thread_followed { t!("rune.teams.unfollowThread") } else { t!("rune.teams.followThread") }).on_press({
                        let post_id = post_id.clone();
                        move |s: &mut App, tx: &mut Tx| toggle_thread_follow(s, tx, &post_id)
                    })));
            for reply in &post.replies {
                let sender = if reply.sender.is_empty() { t!("rune.teams.someone").to_string() } else { reply.sender.clone() };
                post_row = post_row.child(row().key(format!("teams-channel-reply-{}", reply.id)).w_full().pl(16.0)
                    .child(text(format!("{sender}: {}", preview_of(&reply.html))).font(BODY).color(p.muted).wrap()));
            }
            list = list.child(post_row);
        }
        if !state.posts.is_empty() { card = card.child(list); }
        if let Some(parent) = &state.reply_to {
            card = card.child(row().key("teams-channel-reply-banner").w_full().center_y().gap(6.0).px(8.0).py(4.0).radius(5.0).fill(p.layer1)
                .child(text(t!("rune.teams.replyingTo", name = parent)).font(CAPTION).color(p.text).grow(1.0).truncate())
                .child(action(p, "teams-channel-reply-cancel", t!("common.cancel")).on_press(|s: &mut App, tx: &mut Tx| {
                    s.kernel.slots.get_mut(&TEAMS).channels.reply_to = None;
                    tx.instant();
                })));
        }
        let composer = TextInput::new(&state.compose).width(None).height(28.0)
            .placeholder(t!("rune.teams.writeChannelPost")).label(t!("rune.teams.writeChannelPost")).spellcheck(false).plain()
            .on_edit_opt(|s: &mut App| Some(&mut s.kernel.slots.get_mut(&TEAMS).channels.compose))
            .build(&opencode_ui::palette::kit(p)).key("teams-channel-composer").radius(6.0).fill(p.layer1);
        if state.reply_to.is_none() {
            let subject = TextInput::new(&state.subject).width(None).height(28.0)
                .placeholder(t!("rune.teams.channelSubjectPlaceholder")).label(t!("rune.teams.channelSubject")).spellcheck(false).plain()
                .on_edit_opt(|s: &mut App| Some(&mut s.kernel.slots.get_mut(&TEAMS).channels.subject))
                .build(&opencode_ui::palette::kit(p)).key("teams-channel-subject").radius(6.0).fill(p.layer1);
            let has_subject = !state.subject.text.trim().is_empty();
            let announcement = state.announcement && has_subject;
            let mut toggle = row().key("teams-channel-announcement").role("button").label(t!("rune.teams.channelAnnouncement"))
                .px(9.0).h(28.0).center().radius(6.0).fill(if announcement { p.info.alpha(0.18) } else { p.layer1 }).hover(p.hover)
                .child(text(t!("rune.teams.channelAnnouncement")).font(CAPTION).color(if announcement { p.info } else { p.text }));
            if has_subject {
                toggle = toggle.on_press(|s: &mut App, tx: &mut Tx| {
                    let state = &mut s.kernel.slots.get_mut(&TEAMS).channels;
                    state.announcement = !state.announcement;
                    tx.instant();
                });
            }
            card = card.child(row().w_full().gap(6.0).center_y().child(subject.grow(1.0).shrink()).child(toggle));
        }
        card = card.child(row().w_full().gap(6.0).center_y()
            .child(composer.grow(1.0).shrink())
            .child(action(p, "teams-channel-send", t!("rune.teams.post")).on_press(send_channel)));
    }
    widgets::sized_modal("teams-channel-view", p, widgets::DialogSize::Large, widgets::Fit::Anchored,
        widgets::dialog_window(cx, s.effective_zoom()), card)
}
