//! Teams message HTML to readable blocks. This is a small hand parser for
//! the Skype-schema HTML Teams sends: structure tags become blocks, other
//! tags are stripped, links and images are kept as their own rows.

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Para(String),
    Quote(String),
    Code(String, Option<String>),
    Item(String),
    Image(String, Option<String>),
}

fn escape_md(c: char, out: &mut String) {
    if matches!(c, '\\' | '`' | '*' | '_' | '[' | ']' | '#') {
        out.push('\\');
    }
    out.push(c);
}

fn close_link(cur: &mut String, href: &mut Option<String>, open: &mut bool) {
    if *open {
        if let Some(url) = href.take() {
            if url.contains(' ') || url.contains('(') || url.contains(')') {
                cur.push_str(&format!("](<{url}>)"));
            } else {
                cur.push_str(&format!("]({url})"));
            }
        }
        *open = false;
    }
}

fn decode_entities(s: &str) -> String {
    decode_text(s, false)
}

fn decode_text(s: &str, markdown: bool) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '&' {
            out.push(c);
            continue;
        }
        let mut ent = String::new();
        let mut closed = false;
        for nc in chars.by_ref() {
            if nc == ';' {
                closed = true;
                break;
            }
            ent.push(nc);
            if ent.len() > 12 {
                break;
            }
        }
        if !closed {
            out.push('&');
            out.push_str(&ent);
            continue;
        }
        match ent.as_str() {
            "amp" => out.push('&'),
            "lt" if markdown => out.push_str("&lt;"),
            "gt" if markdown => out.push_str("&gt;"),
            "lt" => out.push('<'),
            "gt" => out.push('>'),
            "quot" => out.push('"'),
            "apos" | "#39" => out.push('\''),
            "nbsp" => out.push(' '),
            _ if ent.starts_with("#x") || ent.starts_with("#X") => {
                if let Some(n) = u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32) {
                    out.push(n);
                }
            }
            _ if ent.starts_with('#') => {
                if let Some(n) = ent[1..].parse::<u32>().ok().and_then(char::from_u32) {
                    out.push(n);
                }
            }
            _ => {
                out.push('&');
                out.push_str(&ent);
                out.push(';');
            }
        }
    }
    out
}

fn attr(tag: &str, name: &str) -> Option<String> {
    let bytes = tag.as_bytes();
    let name = name.as_bytes();
    if name.is_empty() {
        return None;
    }
    let mut from = 0;
    while from < bytes.len() {
        let at = bytes[from..].windows(name.len()).position(|window| window.eq_ignore_ascii_case(name))? + from;
        let boundary = at == 0 || bytes[at - 1].is_ascii_whitespace() || bytes[at - 1] == b'<';
        let mut cursor = at + name.len();
        while bytes.get(cursor).is_some_and(|b| b.is_ascii_whitespace()) {
            cursor += 1;
        }
        if boundary && bytes.get(cursor) == Some(&b'=') {
            cursor += 1;
            while bytes.get(cursor).is_some_and(|b| b.is_ascii_whitespace()) {
                cursor += 1;
            }
            let quote = match bytes.get(cursor) {
                Some(b'"') => Some(b'"'),
                Some(b'\'') => Some(b'\''),
                _ => None,
            };
            let start = cursor + usize::from(quote.is_some());
            let end = match quote {
                Some(q) => bytes[start..].iter().position(|b| *b == q).map(|offset| start + offset).unwrap_or(bytes.len()),
                None => bytes[start..].iter().position(|b| b.is_ascii_whitespace() || *b == b'>').map(|offset| start + offset).unwrap_or(bytes.len()),
            };
            return Some(decode_entities(&tag[start..end]));
        }
        from = at + name.len();
    }
    None
}

fn code_language(tag: &str) -> Option<String> {
    let lower = tag.to_lowercase();
    let at = lower.match_indices("class=").find(|(at, _)| {
        *at == 0 || lower.as_bytes()[at - 1].is_ascii_whitespace()
    })?.0;
    let rest = tag.get(at + 6..)?.trim_start();
    let (quote, value) = match rest.as_bytes().first() {
        Some(b'"') => (Some('"'), &rest[1..]),
        Some(b'\'') => (Some('\''), &rest[1..]),
        _ => (None, rest),
    };
    let end = quote.map_or_else(
        || value.find([' ', '>']).unwrap_or(value.len()),
        |quote| value.find(quote).unwrap_or(value.len()),
    );
    value[..end].split_whitespace().find_map(|class| {
        class.strip_prefix("language-").filter(|language| !language.is_empty())
    }).map(str::to_owned)
}

/// Links in document order, for the Shared inspector tab.
pub fn links(html: &str) -> Vec<crate::domain::Link> {
    let mut out = Vec::new();
    let mut rest = html;
    while let Some(at) = rest.to_lowercase().find("<a ") {
        let after = &rest[at..];
        let Some(gt) = after.find('>') else { break };
        let tag = &after[..gt];
        let Some(url) = attr(tag, "href") else {
            rest = &after[gt..];
            continue;
        };
        let inner = &after[gt + 1..];
        let text_end = inner.to_lowercase().find("</a>").unwrap_or(inner.len());
        let text = plain_text(&inner[..text_end]);
        out.push(crate::domain::Link {
            text: if text.is_empty() { url.clone() } else { text },
            url,
        });
        rest = &inner[text_end..];
    }
    out
}

fn tag_texts(html: &str, name: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = html;
    while let Some(at) = rest.find('<') {
        let after = &rest[at + 1..];
        if after.starts_with('/') {
            rest = after;
            continue;
        }
        let mut end = 0;
        for (i, c) in after.char_indices() {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                end = i + c.len_utf8();
            } else {
                break;
            }
        }
        if end == 0 {
            rest = after;
            continue;
        }
        let found = &after[..end];
        let tail = &after[end..];
        let Some(gt) = tail.find('>') else { break };
        let inner = &tail[gt + 1..];
        if found.eq_ignore_ascii_case(name) {
            if tail[..gt].trim_end().ends_with('/') {
                out.push(String::new());
            } else {
                let text_end = inner.find('<').unwrap_or(inner.len());
                out.push(decode_entities(inner[..text_end].trim()));
            }
        }
        rest = inner;
    }
    out
}

fn first_text(html: &str, name: &str) -> Option<String> {
    tag_texts(html, name).into_iter().find(|t| !t.is_empty())
}

fn format_duration(secs: i64) -> String {
    let s = secs.max(0);
    let h = s / 3600;
    let m = (s % 3600) / 60;
    let sec = s % 60;
    if h > 0 {
        if m > 0 {
            format!("{h}h {m}m")
        } else {
            format!("{h}h")
        }
    } else if m > 0 {
        if sec > 0 {
            format!("{m}m {sec}s")
        } else {
            format!("{m}m")
        }
    } else {
        format!("{sec}s")
    }
}

fn call_texts(html: &str) -> Option<Vec<String>> {
    let event = first_text(html, "callEventType");
    let ended_tag = !tag_texts(html, "ended").is_empty();
    let lowered = event.as_deref().unwrap_or("").to_lowercase();
    let (label, started, ended) = if lowered.contains("started") {
        ("Call started", true, false)
    } else if lowered.contains("ended") || (event.is_none() && ended_tag) {
        ("Call ended", false, true)
    } else if lowered.contains("missed") {
        ("Missed call", false, false)
    } else {
        return None;
    };
    let mut title = label.to_string();
    if ended {
        if let Some(secs) = tag_texts(html, "duration").iter().filter_map(|t| t.parse::<i64>().ok()).max() {
            title = format!("{} \u{00b7} {}", title, format_duration(secs));
        }
    }
    let mut out = vec![title];
    if started && first_text(html, "meetingType").is_some_and(|t| t.eq_ignore_ascii_case("Scheduled")) {
        if let (Some(start), Some(end)) = (first_text(html, "startTime"), first_text(html, "endTime")) {
            out.push(format!("Scheduled meeting \u{00b7} {start}\u{2013}{end}"));
        }
    }
    let mut names: Vec<String> = Vec::new();
    for name in tag_texts(html, "displayName") {
        if !name.is_empty() && !names.contains(&name) {
            names.push(name);
        }
    }
    if !names.is_empty() {
        out.push(names.join(", "));
    }
    Some(out)
}

pub fn call_label(html: &str) -> Option<String> {
    call_texts(html).and_then(|texts| texts.into_iter().next())
}

fn escape_text(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        escape_md(c, &mut out);
    }
    out
}

pub fn escape_alt(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '\n' | '\r' => out.push(' '),
            '<' | '>' | '~' | '|' => {
                out.push('\\');
                out.push(c);
            }
            _ => escape_md(c, &mut out),
        }
    }
    out
}

/// Plain text with tags stripped, for chat previews.
pub fn plain_text(html: &str) -> String {
    if let Some(texts) = call_texts(html) {
        return texts.join("\n");
    }
    let mut line = String::new();
    let mut blocks = Vec::new();
    let mut chars = html.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '<' {
            let mut tag = String::new();
            for tc in chars.by_ref() {
                if tc == '>' {
                    break;
                }
                tag.push(tc);
            }
            let lower = tag.to_lowercase();
            if lower.starts_with("img") {
                let is_emoji = attr(&tag, "itemtype").map(|v| v.contains("Emoji")).unwrap_or(false);
                if is_emoji {
                    if let Some(alt) = attr(&tag, "alt").filter(|a| !a.is_empty()) {
                        line.push_str(&alt);
                    }
                } else if attr(&tag, "src").is_some_and(|src| crate::client::gif::media(&src)) {
                    line.push_str("GIF");
                }
                continue;
            }
            if lower.starts_with("br/") || lower == "br" || lower.starts_with("/p") || lower.starts_with("/div") || lower.starts_with("/li") {
                let done = std::mem::take(&mut line);
                if !done.trim().is_empty() {
                    blocks.push(done.trim().to_string());
                }
            }
            continue;
        }
        line.push(c);
    }
    if !line.trim().is_empty() {
        blocks.push(line.trim().to_string());
    }
    decode_entities(&blocks.join("\n"))
}

pub fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn emoji_alt(tag: &str) -> Option<String> {
    let is_emoji = attr(tag, "itemtype").map(|v| v.contains("Emoji")).unwrap_or(false);
    if is_emoji {
        attr(tag, "alt").filter(|a| !a.trim().is_empty())
    } else {
        None
    }
}

fn emoji_inline(tag: &str) -> Option<(String, String)> {
    let is_emoji = attr(tag, "itemtype").map(|v| v.contains("Emoji")).unwrap_or(false);
    if !is_emoji {
        return None;
    }
    let itemid = attr(tag, "itemid").filter(|k| crate::emoji::is_pack_key(k));
    if let Some(src) = attr(tag, "src").filter(|src| src.starts_with("https://")) {
        let name = itemid.or_else(|| crate::emoji::url_key(&src)).unwrap_or_else(|| crate::emoji::custom_name(&src));
        return Some((name, src));
    }
    if let Some(key) = itemid {
        return Some((key.clone(), crate::emoji::cdn_url(&key)));
    }
    let src = attr(tag, "src")?;
    if let Some(key) = crate::emoji::url_key(&src) {
        return Some((key.clone(), crate::emoji::cdn_url(&key)));
    }
    Some((crate::emoji::custom_name(&src), src))
}

/// Inline emoji pictures in document order as (shortcode name, fetch URL), for the image queue.
pub fn inline_emojis(html: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut chars = html.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '<' {
            continue;
        }
        let mut tag = String::new();
        for tc in chars.by_ref() {
            if tc == '>' {
                break;
            }
            tag.push(tc);
        }
        if let Some(pair) = emoji_inline(&tag) {
            out.push(pair);
        }
    }
    out
}

/// Parse message HTML into display blocks.
pub fn blocks(html: &str) -> Vec<Block> {
    if let Some(texts) = call_texts(html) {
        return texts.iter().map(|t| Block::Para(escape_text(t))).collect();
    }
    #[derive(PartialEq, Clone, Copy)]
    enum Mode {
        Para,
        Quote,
        Code,
        Item,
    }
    let mut out: Vec<Block> = Vec::new();
    let mut mode = Mode::Para;
    let mut cur = String::new();
    let mut ol_counters: Vec<u32> = Vec::new();
    let mut table: Option<Vec<Vec<String>>> = None;
    let mut link_href: Option<String> = None;
    let mut link_open = false;
    let mut mention_span = false;
    let mut pre_language: Option<String> = None;
    let flush = |mode: Mode, cur: &mut String, out: &mut Vec<Block>, language: &Option<String>| {
        let text = decode_text(cur, mode != Mode::Code).trim().to_string();
        cur.clear();
        if text.is_empty() {
            return;
        }
        out.push(match mode {
            Mode::Para => Block::Para(text),
            Mode::Quote => Block::Quote(text),
            Mode::Code => Block::Code(text, language.clone()),
            Mode::Item => Block::Item(text),
        });
    };
    let mut chars = html.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '<' {
            if mode == Mode::Code {
                cur.push(c);
            } else {
                escape_md(c, &mut cur);
            }
            continue;
        }
        let mut tag = String::new();
        for tc in chars.by_ref() {
            if tc == '>' {
                break;
            }
            tag.push(tc);
        }
        let lower = tag.to_lowercase();
        let name = lower.trim_start_matches('/').split([' ', '/']).next().unwrap_or("");
        match name {
            "blockquote" => {
                close_link(&mut cur, &mut link_href, &mut link_open);
                flush(mode, &mut cur, &mut out, &pre_language);
                mode = if lower.starts_with('/') { Mode::Para } else { Mode::Quote };
            }
            "pre" => {
                let opening = !lower.starts_with('/');
                close_link(&mut cur, &mut link_href, &mut link_open);
                flush(mode, &mut cur, &mut out, &pre_language);
                mode = if opening { Mode::Code } else { Mode::Para };
                pre_language = if opening { code_language(&tag) } else { None };
            }
            "code" => {
                if mode != Mode::Code {
                    cur.push('`');
                }
            }
            "li" => {
                close_link(&mut cur, &mut link_href, &mut link_open);
                flush(mode, &mut cur, &mut out, &pre_language);
                if !lower.starts_with('/') {
                    mode = Mode::Item;
                    if let Some(count) = ol_counters.last_mut() {
                        *count += 1;
                        cur.push_str(&format!("{count}. "));
                    }
                }
            }
            "ol" => {
                close_link(&mut cur, &mut link_href, &mut link_open);
                flush(mode, &mut cur, &mut out, &pre_language);
                if lower.starts_with('/') {
                    ol_counters.pop();
                } else {
                    ol_counters.push(0);
                }
            }
            "table" if !lower.starts_with('/') && table.is_none() => {
                flush(mode, &mut cur, &mut out, &pre_language);
                table = Some(Vec::new());
            }
            "table" if lower.starts_with('/') && table.is_some() => {
                let rows = table.take().unwrap();
                cur.clear();
                let width = rows.iter().map(Vec::len).max().unwrap_or(0);
                if width > 0 {
                    let mut lines = Vec::new();
                    for mut cells in rows {
                        cells.resize(width, String::new());
                        lines.push(format!("| {} |", cells.join(" | ")));
                        if lines.len() == 1 {
                            lines.push(format!("{}|", "| --- ".repeat(width)));
                        }
                    }
                    out.push(Block::Para(lines.join("\n")));
                }
            }
            "tr" if table.is_some() => {
                if !lower.starts_with('/') {
                    table.as_mut().unwrap().push(Vec::new());
                }
                cur.clear();
            }
            "td" | "th" if table.is_some() => {
                close_link(&mut cur, &mut link_href, &mut link_open);
                if lower.starts_with('/') && let Some(row) = table.as_mut().and_then(|rows| rows.last_mut()) {
                    row.push(decode_entities(&cur).split_whitespace().collect::<Vec<_>>().join(" ").replace('|', "\\|"));
                }
                cur.clear();
            }
            "p" | "div" if table.is_some() => cur.push(' '),
            "td" | "th" => {
                if lower.starts_with('/') && !cur.is_empty() && !cur.ends_with(' ') {
                    cur.push(' ');
                }
            }
            "p" | "div" | "tr" => {
                close_link(&mut cur, &mut link_href, &mut link_open);
                flush(mode, &mut cur, &mut out, &pre_language);
            }
            "br" => cur.push('\n'),
            "img" => {
                close_link(&mut cur, &mut link_href, &mut link_open);
                if let Some((name, _)) = emoji_inline(&tag) {
                    cur.push_str(&format!(":{name}:"));
                } else if let Some(face) = emoji_alt(&tag) {
                    cur.push_str(&face);
                } else {
                    flush(mode, &mut cur, &mut out, &pre_language);
                    if let Some(src) = attr(&tag, "src") {
                        out.push(Block::Image(src, attr(&tag, "alt")));
                    }
                }
            }
            "a" => {
                if mode != Mode::Code {
                    if lower.starts_with('/') {
                        close_link(&mut cur, &mut link_href, &mut link_open);
                    } else {
                        close_link(&mut cur, &mut link_href, &mut link_open);
                        if let Some(url) = attr(&tag, "href") {
                            cur.push('[');
                            link_href = Some(url);
                        }
                        link_open = true;
                    }
                }
            }
            "b" | "strong" => {
                if mode != Mode::Code {
                    cur.push_str("**");
                }
            }
            "i" | "em" => {
                if mode != Mode::Code {
                    cur.push('*');
                }
            }
            "s" | "del" | "strike" => {
                if mode != Mode::Code {
                    cur.push_str("~~");
                }
            }
            "at" | "atmention" => {
                if mode != Mode::Code {
                    cur.push_str("**");
                }
            }
            "span" => {
                if lower.contains("mention") && !lower.starts_with('/') {
                    if mode != Mode::Code {
                        cur.push_str("**");
                    }
                    mention_span = true;
                } else if lower.starts_with('/') && mention_span {
                    if mode != Mode::Code {
                        cur.push_str("**");
                    }
                    mention_span = false;
                }
            }
            _ if name.len() == 2 && name.starts_with('h') && name.as_bytes().get(1).is_some_and(|b| (b'1'..=b'6').contains(b)) => {
                close_link(&mut cur, &mut link_href, &mut link_open);
                flush(mode, &mut cur, &mut out, &pre_language);
                if !lower.starts_with('/') {
                    let level = name.as_bytes()[1] - b'0';
                    cur.push_str(&"#".repeat(level as usize));
                    cur.push(' ');
                }
            }
            _ => {}
        }
    }
    close_link(&mut cur, &mut link_href, &mut link_open);
    flush(mode, &mut cur, &mut out, &pre_language);
    out
}
