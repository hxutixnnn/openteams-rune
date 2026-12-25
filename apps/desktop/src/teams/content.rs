use session_view::palette::Elevate;
use std::collections::HashMap;

use opencode_i18n::t;
use rune::TextStyle;
use rune::{El, Tx, el, row, text};

use teams_core::domain::{Chat, Message};

use crate::App;
use crate::palette::Pal;

use super::{CAPTION, TEAMS};
use super::util::message_text;

fn emoji_prose(md: &str) -> String {
    if md.is_ascii() { return md.to_owned(); }
    teams_core::emoji::map_prose(md, |key, _| format!(":{key}:"))
}

pub(crate) fn shortcode_keys(md: &str) -> Vec<String> {
    let bytes = md.as_bytes();
    let name = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'+' | b'-');
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(off) = bytes.get(i..).and_then(|rest| rest.iter().position(|&b| b == b':')) {
        let open = i + off;
        let len = bytes[open + 1..].iter().take_while(|&&b| name(b)).count();
        let close = open + 1 + len;
        if len > 0 && bytes.get(close) == Some(&b':') {
            out.push(md[open + 1..close].to_string());
            i = close + 1;
        } else {
            i = open + 1;
        }
    }
    out
}

fn bold_mentions(md: &str, name: &str) -> String {
    let needle = format!("@{name}");
    let mut out = String::with_capacity(md.len());
    let mut in_code = false;
    for line in md.split_inclusive('\n') {
        if line.trim_start().starts_with("```") {
            in_code = !in_code;
            out.push_str(line);
            continue;
        }
        if in_code {
            out.push_str(line);
            continue;
        }
        let mut rest = line;
        loop {
            let Some(at) = rest.find(&needle) else {
                out.push_str(rest);
                break;
            };
            let already = at >= 2 && rest[..at].ends_with("**");
            out.push_str(&rest[..at]);
            if already {
                out.push_str(&needle);
            } else {
                out.push_str("**");
                out.push_str(&needle);
                out.push_str("**");
            }
            rest = &rest[at + needle.len()..];
        }
    }
    out
}

fn push_block(md: &mut String, text: &str, list: bool) {
    if text.trim().is_empty() {
        return;
    }
    if list {
        if !md.is_empty() && !md.ends_with('\n') {
            md.push('\n');
        }
    } else if !md.is_empty() {
        md.push_str("\n\n");
    }
    md.push_str(text);
}

pub(crate) fn body_markdown(message: &Message, by_id: &HashMap<String, &Message>, gifs: &mut Vec<String>) -> String {
    use teams_core::html::Block;
    let mut md = String::new();
    let mut has_quote = false;
    for block in teams_core::html::blocks(&message.html) {
        match block {
            Block::Para(t) => push_block(&mut md, &emoji_prose(&t), false),
            Block::Item(t) => {
                let numbered = t.split_once(". ").is_some_and(|(head, _)| !head.is_empty() && head.bytes().all(|b| b.is_ascii_digit()));
                let text = if numbered { t } else { format!("- {t}") };
                push_block(&mut md, &emoji_prose(&text), true);
            }
            Block::Quote(t) => {
                has_quote = true;
                let text: Vec<String> = t.lines().map(|line| format!("> {line}")).collect();
                push_block(&mut md, &emoji_prose(&text.join("\n")), false);
            }
            Block::Code(t, language) => {
                let fence = language.as_deref().and_then(super::formatting::normalize_code_language)
                    .map_or_else(|| "```".to_owned(), |lang| format!("```{lang}"));
                push_block(&mut md, &format!("{fence}\n{}\n```", t.trim_end_matches('\n')), false);
            }
            Block::Image(url, _) if message.html.contains("schema.skype.com/Giphy") && teams_core::client::gif::media(&url) => {
                gifs.push(url);
            }
            Block::Image(url, alt) => {
                let dest = if url.contains([' ', '(', ')']) { format!("<{url}>") } else { url.clone() };
                let alt = teams_core::html::escape_alt(&alt.unwrap_or_default());
                let alt = if alt.trim().is_empty() { "image".to_owned() } else { alt.trim().to_owned() };
                push_block(&mut md, &format!("![{alt}]({dest})"), false);
            }
        }
    }
    for mention in &message.mentions {
        if !mention.name.is_empty() {
            md = bold_mentions(&md, &mention.name);
        }
    }
    if !has_quote {
        if let Some(reply) = &message.reply_to {
            if let Some(original) = by_id.get(&reply.message_id) {
                let who = if original.sender_name.is_empty() { t!("rune.teams.reply").to_string() } else { original.sender_name.clone() };
                let mut preview = teams_core::html::one_line(&message_text(original));
                if preview.chars().count() > 140 {
                    preview = format!("{}…", preview.chars().take(140).collect::<String>());
                }
                if !preview.is_empty() {
                    md = format!("> **{who}** {preview}\n\n{md}");
                }
            }
        }
    }
    for attachment in &message.attachments {
        if attachment.url.is_empty() {
            continue;
        }
        let label = if attachment.name.is_empty() { t!("rune.teams.sharedFile") } else { &attachment.name };
        let size = if attachment.size.is_empty() { String::new() } else { format!(" ({})", attachment.size) };
        let dest = if attachment.url.contains([' ', '(', ')']) { format!("<{}>", attachment.url) } else { attachment.url.clone() };
        md = format!("{md}\n\n📎 [{label}]({dest}){size}");
    }
    md.trim().to_string()
}

pub(crate) fn glyph_key(glyph: &str) -> Option<String> {
    let mut found = None;
    let mapped = teams_core::emoji::map_prose(glyph, |key, _| {
        found = Some(key.to_string());
        String::new()
    });
    mapped.is_empty().then_some(found).flatten()
}

pub(crate) fn jumbo_row(s: &App, p: &Pal, id: &str, items: &[serde_json::Value]) -> El {
    let mut strip = row().key(format!("teams-jumbo-{id}")).gap(4.0).py(2.0);
    for (index, item) in items.iter().enumerate() {
        let loaded = item["url"].as_str().and_then(|url| s.composer_ext.attach.store.markdown.read_image(None, url).ok().flatten());
        let face = match loaded {
            Some(img) if img.is_ready() && img.error().is_none() => {
                el().key(format!("teams-jumbo-item-{id}-{index}")).size(50.0, 50.0).pixels_fit(img.pixels(), rune::SurfaceFit::Fit)
            }
            _ => text(item["glyph"].as_str().unwrap_or_default().to_owned())
                .key(format!("teams-jumbo-glyph-{id}-{index}"))
                .font(TextStyle::new(40.0, 400.0))
                .color(p.text),
        };
        strip = strip.child(face);
    }
    strip
}

pub fn pack_face(s: &App, key: &str, size: f32, p: &Pal) -> El {
    if let Some(face) = super::custom_emoji::face(s, p, key, size) {
        return face;
    }
    let url = teams_core::emoji::artwork(key).unwrap_or_else(|| teams_core::emoji::cdn_url(key));
    match s.composer_ext.attach.store.markdown.read_image(None, &url) {
        Ok(Some(img)) if img.is_ready() && img.error().is_none() => el().size(size, size).pixels_fit(img.pixels(), rune::SurfaceFit::Fit),
        _ => text(key.to_owned()).font(CAPTION).color(p.muted).w(size).truncate(),
    }
}

pub(crate) fn reaction_metadata(message: &Message, chat: &Chat, own_id: &str) -> Vec<serde_json::Value> {
    let props = message.properties.as_deref().and_then(|raw| serde_json::from_str::<serde_json::Value>(raw).ok()).unwrap_or_default();
    let normalize = |id: &str| id.trim_start_matches("8:orgid:").to_ascii_lowercase();
    message.reactions.iter().map(|reaction| {
        let mut names = Vec::new();
        let mut users = std::collections::HashSet::new();
        let mut mine = false;
        for source in [&props["emotions"], &props["reactions"]] {
            let entries = source.as_array().into_iter().flatten().filter(|item| item["key"] == reaction.key || item["type"] == reaction.key)
                .chain(source.get(&reaction.key));
            for entry in entries {
                let people = entry["users"].as_array().or_else(|| entry.as_array()).map(Vec::as_slice).unwrap_or_else(|| std::slice::from_ref(entry));
                for person in people {
                    let Some(id) = person["mri"].as_str().or_else(|| person["userId"].as_str()).or_else(|| person.as_str()).filter(|id| !id.is_empty()) else { continue };
                    let key = normalize(id);
                    if !users.insert(key.clone()) { continue; }
                    if key == normalize(own_id) {
                        mine = true;
                    } else if let Some(name) = chat.members.iter().find(|m| normalize(&m.id) == key).map(|m| m.name.as_str())
                        .filter(|name| !name.is_empty()).or_else(|| person["displayName"].as_str()) {
                        names.push(name);
                    }
                }
            }
        }
        serde_json::json!({"key": reaction.key, "count": users.len().max(reaction.count as usize), "mine": mine, "names": names})
    }).collect()
}

fn own_reaction(meta: &serde_json::Value, key: &str) -> bool {
    meta["reactions"].as_array().into_iter().flatten().any(|r| r["key"] == key && r["mine"] == true)
}

fn toggle_reaction(s: &mut App, msg_id: &str, key: &str, mine: bool) {
    let active_sid = match &*s.route {
        crate::Route::Session { id, .. } => id.clone(),
        _ => return,
    };
    let (session, chat_id, added) = {
        let slot = s.kernel.slots.get_mut(&TEAMS);
        let entry = slot.local_reactions.entry((msg_id.to_string(), key.to_string())).or_insert(mine);
        *entry = !*entry;
        let added = *entry;
        slot.reaction_version = slot.reaction_version.wrapping_add(1);
        if added {
            teams_core::recent_emoji::record_use(&mut slot.recent_emoji, key);
            if let Some(cache) = slot.cache.clone() {
                let _ = teams_core::recent_emoji::save(&cache, &slot.recent_emoji);
            }
        }
        (slot.session.clone(), slot.chat_by_session.get(&active_sid).cloned(), added)
    };
    let (Some(session), Some(chat_id)) = (session, chat_id) else {
        return;
    };
    if super::custom_emoji::lookup(s, key).is_some() {
        super::custom_emoji::set_reaction(s, msg_id, key, added);
        return;
    }
    let msg_id = msg_id.to_string();
    let key = key.to_string();
    std::thread::spawn(move || {
        if added {
            let _ = teams_core::client::set_reaction(&session, &chat_id, &msg_id, &key);
        } else {
            let _ = teams_core::client::remove_reaction(&session, &chat_id, &msg_id, &key);
        }
    });
}

pub(crate) fn react_latest(s: &mut App) -> bool {
    let active_sid = match &*s.route {
        crate::Route::Session { id, .. } => id.clone(),
        _ => return false,
    };
    let found = {
        let slot = s.kernel.slots.get(&TEAMS);
        s.transcripts
            .get(&active_sid)
            .into_iter()
            .flat_map(|transcript| transcript.messages.iter().rev())
            .find_map(|item| {
                let id = match item {
                    opencode_kit::model::Message::User { id, .. } => id.as_str(),
                    opencode_kit::model::Message::Assistant(message) => message.id.as_str(),
                    _ => return None,
                };
                let meta = &s.fixture_run.fixture["teams"]["messages"][id];
                let mid = meta["messageId"].as_str().filter(|mid| !mid.is_empty())?;
                if slot.message_deleted(meta) {
                    return None;
                }
                Some((mid.to_string(), own_reaction(meta, "like")))
            })
    };
    let Some((mid, mine)) = found else { return false };
    toggle_reaction(s, &mid, "like", mine);
    true
}

pub(crate) fn reaction_strip(s: &App, p: &Pal, id: &str, meta: &serde_json::Value) -> Option<El> {
    let msg_id = meta["messageId"].as_str().filter(|m| !m.is_empty())?;
    let local = &s.kernel.slots.get(&TEAMS).local_reactions;
    let mut counts: Vec<(String, usize, bool)> = Vec::new();
    if let Some(arr) = meta["reactions"].as_array() {
        for item in arr {
            let Some(k) = item["key"].as_str() else { continue };
            let base = item["count"].as_u64().unwrap_or(0) as usize;
            let mine = item["mine"] == true;
            let active = local.get(&(msg_id.to_string(), k.to_string())).copied().unwrap_or(mine);
            let total = base.saturating_sub(usize::from(mine)) + usize::from(active);
            if total > 0 {
                counts.push((k.to_string(), total, active));
            }
        }
    }
    for ((m, k), &active) in local {
        if m == msg_id && active && !counts.iter().any(|(ek, _, _)| ek == k) {
            counts.push((k.clone(), 1, true));
        }
    }
    if counts.is_empty() {
        return None;
    }
    let mut strip = row().key(format!("teams-reactions-{id}")).center_y().gap(4.0).wrap();
    for (rkey, count, active) in counts {
        let mid_owned = msg_id.to_string();
        let rk_owned = rkey.clone();
        let glyph = match super::custom_emoji::face(s, p, &rkey, 16.0) {
            Some(face) => face,
            None => {
                let image = teams_core::emoji::artwork(&rkey)
                    .or_else(|| teams_core::emoji::is_pack_key(&rkey).then(|| teams_core::emoji::cdn_url(&rkey)))
                    .and_then(|url| s.composer_ext.attach.store.markdown.image(None, &url))
                    .filter(|img| img.is_ready() && img.error().is_none());
                match image {
                    Some(img) => el().size(16.0, 16.0).pixels_fit(img.pixels(), rune::SurfaceFit::Fill),
                    None => text(rkey.clone()).font(CAPTION).color(p.muted),
                }
            }
        };
        let mine = own_reaction(meta, &rkey);
        let mut people = Vec::new();
        if active { people.push(t!("rune.teams.you").to_owned()); }
        if let Some(item) = meta["reactions"].as_array().into_iter().flatten().find(|r| r["key"] == rkey) {
            people.extend(item["names"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(str::to_owned)));
        }
        if people.is_empty() {
            people.push(format!("{count} reacted"));
        } else if people.len() < count {
            people.push(format!("{} more", count - people.len()));
        }
        let fill = if active { p.info.alpha(0.15) } else { p.layer2 };
        strip = strip.child(
            row()
                .key(format!("teams-pill-{id}-{rkey}"))
                .role("button")
                .label(format!("Toggle {rkey} reaction ({count})"))
                .help(format!("{rkey}: {}", people.join(", ")))
                .border(1.0, if active { p.info } else { p.info.alpha(0.0) })
                .center_y()
                .gap(4.0)
                .px(7.0)
                .py(2.0)
                .radius(10.0)
                .fill(fill)
                .on_press(move |s: &mut App, _tx: &mut Tx| {
                    toggle_reaction(s, &mid_owned, &rk_owned, mine);
                })
                .child(glyph)
                .child(text(count.to_string()).font(CAPTION).color(p.text)),
        );
    }
    Some(strip)
}

pub(crate) fn quick_reactions(s: &App, p: &Pal, id: &str, msg_id: &str) -> El {
    let slot = s.kernel.slots.get(&TEAMS);
    let local = &slot.local_reactions;
    let mut strip = row().key(format!("teams-quick-{id}")).center_y().gap(1.0)
        .px(4.0).py(3.0).radius(15.0).fill(p.bg_base).elevate(p.raised);
    for rkey in teams_core::recent_emoji::quick_reactions(&slot.recent_emoji) {
        let mid_owned = msg_id.to_string();
        let rk_owned = rkey.clone();
        let mine = own_reaction(&s.fixture_run.fixture["teams"]["messages"][id], &rkey);
        let active = local.get(&(msg_id.to_string(), rkey.clone())).copied().unwrap_or(mine);
        strip = strip.child(
            row()
                .key(format!("teams-react-{id}-{rkey}"))
                .role("button")
                .label(t!("rune.teams.reactWith", name = rkey))
                .px(3.0)
                .py(2.0)
                .radius(8.0)
                .fill(if active { p.info.alpha(0.18) } else { p.layer1 })
                .hover(p.hover)
                .on_press(move |s: &mut App, _tx: &mut Tx| {
                    toggle_reaction(s, &mid_owned, &rk_owned, mine);
                })
                .child(pack_face(s, &rkey, 28.0, p)),
        );
    }
    strip
}

pub fn emoji_page(s: &App, filter: &str) -> usize {
    let (page_filter, page) = &s.kernel.slots.untracked(&TEAMS).emoji_page;
    if page_filter == filter { *page } else { 0 }
}

pub fn emoji_turn_page(s: &mut App, filter: &str, pages: usize) {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let page = if slot.emoji_page.0 == filter { slot.emoji_page.1 } else { 0 };
    slot.emoji_page = (filter.to_string(), (page + 1) % pages.max(1));
}

pub fn recent_emoji(s: &App) -> &[teams_core::recent_emoji::Entry] {
    &s.kernel.slots.untracked(&TEAMS).recent_emoji
}

pub fn touch_recent_emoji(s: &mut App, key: &str) {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    teams_core::recent_emoji::touch(&mut slot.recent_emoji, key);
    if let Some(cache) = slot.cache.clone() {
        let _ = teams_core::recent_emoji::save(&cache, &slot.recent_emoji);
    }
}
