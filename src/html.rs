//! Teams message HTML to readable blocks. This is a small hand parser for
//! the Skype-schema HTML Teams sends: structure tags become blocks, other
//! tags are stripped, links and images are kept as their own rows.

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Para(String),
    Quote(String),
    Code(String),
    Item(String),
    Image(String),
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
    let needle = format!("{name}=");
    let at = tag.to_lowercase().find(&needle)?;
    let rest = &tag[at + needle.len()..];
    let rest = rest.trim_start_matches(['"', '\'']);
    let end = rest.find(['"', '\'', '>', ' ']).unwrap_or(rest.len());
    Some(decode_entities(&rest[..end]))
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

/// Plain text with tags stripped, for chat previews.
pub fn plain_text(html: &str) -> String {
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

/// Parse message HTML into display blocks.
pub fn blocks(html: &str) -> Vec<Block> {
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
    let mut link_href: Option<String> = None;
    let mut link_open = false;
    let flush = |mode: Mode, cur: &mut String, out: &mut Vec<Block>| {
        let text = decode_entities(cur).trim().to_string();
        cur.clear();
        if text.is_empty() {
            return;
        }
        out.push(match mode {
            Mode::Para => Block::Para(text),
            Mode::Quote => Block::Quote(text),
            Mode::Code => Block::Code(text),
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
                flush(mode, &mut cur, &mut out);
                mode = if lower.starts_with('/') { Mode::Para } else { Mode::Quote };
            }
            "pre" => {
                close_link(&mut cur, &mut link_href, &mut link_open);
                flush(mode, &mut cur, &mut out);
                mode = if lower.starts_with('/') { Mode::Para } else { Mode::Code };
            }
            "code" => {
                if mode != Mode::Code {
                    cur.push('`');
                }
            }
            "li" => {
                close_link(&mut cur, &mut link_href, &mut link_open);
                flush(mode, &mut cur, &mut out);
                if !lower.starts_with('/') {
                    mode = Mode::Item;
                }
            }
            "p" | "div" | "tr" => {
                close_link(&mut cur, &mut link_href, &mut link_open);
                flush(mode, &mut cur, &mut out);
            }
            "br" => cur.push('\n'),
            "img" => {
                close_link(&mut cur, &mut link_href, &mut link_open);
                flush(mode, &mut cur, &mut out);
                if let Some(src) = attr(&tag, "src") {
                    out.push(Block::Image(src));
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
            _ if name.len() == 2 && name.starts_with('h') && name.as_bytes().get(1).is_some_and(|b| (b'1'..=b'6').contains(b)) => {
                close_link(&mut cur, &mut link_href, &mut link_open);
                flush(mode, &mut cur, &mut out);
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
    flush(mode, &mut cur, &mut out);
    out
}
