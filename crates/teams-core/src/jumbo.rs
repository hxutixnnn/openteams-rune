pub const MAX_JUMBO: usize = 3;

const EMOJI_ITEMTYPE: &str = "schema.skype.com/Emoji";
const SKIN_TONES: std::ops::RangeInclusive<char> = '\u{1f3fb}'..='\u{1f3ff}';
const BLOCKING_ELEMENTS: [&str; 4] = ["table", "attachment", "blockquote", "pre"];
const VOID_ELEMENTS: [&str; 14] = [
    "area",
    "base",
    "br",
    "col",
    "embed",
    "hr",
    "img",
    "input",
    "link",
    "meta",
    "param",
    "source",
    "track",
    "wbr",
];
const MAX_DEPTH: usize = 64;
const IGNORED_CHARACTERS: [char; 5] = ['\u{a0}', '\u{200b}', '\u{200c}', '\u{200d}', '\u{feff}'];
const ZERO_WIDTH_JOINER: char = '\u{200d}';

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JumboEmoji {
    pub id: Option<String>,
    pub glyph: String,
}

struct Tag {
    name: String,
    attributes: Vec<(String, String)>,
    self_closing: bool,
}

enum Node {
    Text(String),
    Start(Tag),
    End(String),
}

#[derive(Default)]
struct Scan {
    emoticons: Vec<JumboEmoji>,
    text: String,
    break_pending: bool,
    break_before_content: bool,
    blocked: bool,
    open: Vec<String>,
}

impl Scan {
    fn content_follows(&mut self) {
        if self.break_pending {
            self.break_before_content = true;
        }
    }
}

pub fn detect(html: &str) -> Option<Vec<JumboEmoji>> {
    let nodes = parse_nodes(html);
    let mut scan = Scan::default();
    walk(&nodes, &mut scan);
    if scan.blocked || scan.break_before_content {
        return None;
    }
    let text = scan.text;
    let found = match (scan.emoticons.is_empty(), without_ignored(&text).trim().is_empty()) {
        (false, true) => scan.emoticons,
        (true, false) => unicode_emoji(text.trim())?,
        _ => return None,
    };
    (1..=MAX_JUMBO).contains(&found.len()).then_some(found)
}

fn walk(nodes: &[Node], scan: &mut Scan) {
    let mut index = 0;
    while index < nodes.len() {
        if scan.blocked {
            return;
        }
        match &nodes[index] {
            Node::Text(raw) => {
                if !without_ignored(raw).trim().is_empty() {
                    scan.content_follows();
                    scan.text.push_str(raw);
                }
                index += 1;
            }
            Node::End(name) => {
                if let Some(position) = scan.open.iter().rposition(|open| open == name) {
                    scan.open.truncate(position);
                }
                index += 1;
            }
            Node::Start(tag) => {
                index += 1;
                index = visit_start(tag, nodes, index, scan);
            }
        }
    }
}

fn visit_start(tag: &Tag, nodes: &[Node], next: usize, scan: &mut Scan) -> usize {
    if BLOCKING_ELEMENTS.contains(&tag.name.as_str()) {
        scan.blocked = true;
        return next;
    }
    if tag.name == "br" {
        scan.break_pending = true;
        return next;
    }
    if tag.name == "img" {
        if !is_emoji_image(tag) {
            scan.blocked = true;
            return next;
        }
        scan.content_follows();
        let raw = attribute(tag, "alt").unwrap_or_default().to_owned();
        scan.emoticons.push(JumboEmoji {
            id: identifier(tag),
            glyph: without_repeated_skin_tone(&raw),
        });
        return next;
    }
    if tag.name == "emoji" {
        let (inner, after) = element_text(nodes, next, &tag.name);
        scan.content_follows();
        let raw = match attribute(tag, "alt") {
            Some(alt) if !alt.is_empty() => alt.to_owned(),
            _ => inner,
        };
        scan.emoticons.push(JumboEmoji {
            id: identifier(tag),
            glyph: without_repeated_skin_tone(&raw),
        });
        return after;
    }
    if tag.self_closing || VOID_ELEMENTS.contains(&tag.name.as_str()) {
        return next;
    }
    scan.open.push(tag.name.clone());
    if scan.open.len() > MAX_DEPTH {
        scan.blocked = true;
    }
    next
}

fn is_emoji_image(tag: &Tag) -> bool {
    attribute(tag, "itemtype").is_some_and(|itemtype| itemtype.contains(EMOJI_ITEMTYPE))
}

fn identifier(tag: &Tag) -> Option<String> {
    attribute(tag, "itemid")
        .or_else(|| attribute(tag, "id"))
        .map(str::to_owned)
        .or_else(|| {
            attribute(tag, "src")
                .filter(|src| crate::client::media_access(src).is_ok())
                .map(|src| crate::emoji::url_key(src).unwrap_or_else(|| crate::emoji::custom_name(src)))
        })
}

fn attribute<'a>(tag: &'a Tag, name: &str) -> Option<&'a str> {
    tag.attributes
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}

fn element_text(nodes: &[Node], from: usize, name: &str) -> (String, usize) {
    let mut depth = 0usize;
    let mut text = String::new();
    let mut index = from;
    while index < nodes.len() {
        match &nodes[index] {
            Node::Text(raw) => text.push_str(raw),
            Node::Start(tag)
                if tag.name == name
                    && !tag.self_closing
                    && !VOID_ELEMENTS.contains(&tag.name.as_str()) =>
            {
                depth += 1;
            }
            Node::End(end) if end == name => {
                if depth == 0 {
                    return (text, index + 1);
                }
                depth -= 1;
            }
            _ => {}
        }
        index += 1;
    }
    (text, nodes.len())
}

fn parse_nodes(source: &str) -> Vec<Node> {
    let bytes = source.as_bytes();
    let mut nodes = Vec::new();
    let mut cursor = 0usize;
    let mut text_start = 0usize;
    while cursor < bytes.len() {
        if bytes[cursor] != b'<' {
            cursor += 1;
            continue;
        }
        let tail = &source[cursor..];
        if tail.starts_with("<!--") {
            let end = tail
                .find("-->")
                .map_or(bytes.len(), |offset| cursor + offset + 3);
            push_text(&mut nodes, &source[text_start..cursor]);
            cursor = end;
            text_start = cursor;
            continue;
        }
        let Some(end) = tag_end(source, cursor) else {
            break;
        };
        push_text(&mut nodes, &source[text_start..cursor]);
        if let Some(node) = parse_tag(&source[cursor + 1..end]) {
            nodes.push(node);
        }
        cursor = end + 1;
        text_start = cursor;
    }
    push_text(&mut nodes, &source[text_start..]);
    nodes
}

fn push_text(nodes: &mut Vec<Node>, raw: &str) {
    if !raw.is_empty() {
        nodes.push(Node::Text(decode_entities(raw)));
    }
}

fn tag_end(source: &str, start: usize) -> Option<usize> {
    let bytes = source.as_bytes();
    let mut index = start + 1;
    let mut quote: Option<u8> = None;
    while index < bytes.len() {
        let byte = bytes[index];
        match quote {
            Some(open) if byte == open => quote = None,
            Some(_) => {}
            None if byte == b'"' || byte == b'\'' => quote = Some(byte),
            None if byte == b'>' => return Some(index),
            None => {}
        }
        index += 1;
    }
    None
}

fn parse_tag(raw: &str) -> Option<Node> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(rest) = trimmed.strip_prefix('/') {
        let name = read_name(rest).to_lowercase();
        return (!name.is_empty()).then(|| Node::End(name));
    }
    if trimmed.starts_with('!') || trimmed.starts_with('?') {
        return None;
    }
    let raw_name = read_name(trimmed);
    if raw_name.is_empty() {
        return None;
    }
    let body = &trimmed[raw_name.len()..];
    Some(Node::Start(Tag {
        name: raw_name.to_lowercase(),
        self_closing: body.trim_end().ends_with('/'),
        attributes: read_attributes(body),
    }))
}

fn read_name(source: &str) -> &str {
    let end = source
        .char_indices()
        .find(|&(_, character)| {
            !(character.is_alphanumeric() || matches!(character, '-' | '_' | ':'))
        })
        .map_or(source.len(), |(index, _)| index);
    &source[..end]
}

fn read_attributes(body: &str) -> Vec<(String, String)> {
    let characters: Vec<char> = body.chars().collect();
    let mut attributes = Vec::new();
    let mut index = 0;
    while index < characters.len() {
        while index < characters.len()
            && (characters[index].is_whitespace() || characters[index] == '/')
        {
            index += 1;
        }
        if index >= characters.len() {
            break;
        }
        let name_start = index;
        while index < characters.len()
            && !characters[index].is_whitespace()
            && characters[index] != '='
            && characters[index] != '/'
        {
            index += 1;
        }
        let name: String = characters[name_start..index]
            .iter()
            .collect::<String>()
            .to_lowercase();
        while index < characters.len() && characters[index].is_whitespace() {
            index += 1;
        }
        let mut value = String::new();
        if index < characters.len() && characters[index] == '=' {
            index += 1;
            while index < characters.len() && characters[index].is_whitespace() {
                index += 1;
            }
            if index < characters.len()
                && (characters[index] == '"' || characters[index] == '\'')
            {
                let quote = characters[index];
                index += 1;
                let value_start = index;
                while index < characters.len() && characters[index] != quote {
                    index += 1;
                }
                value = characters[value_start..index].iter().collect();
                index += 1;
            } else {
                let value_start = index;
                while index < characters.len() && !characters[index].is_whitespace() {
                    index += 1;
                }
                value = characters[value_start..index].iter().collect();
            }
        }
        if !name.is_empty() {
            attributes.push((name, decode_entities(&value)));
        }
    }
    attributes
}

fn decode_entities(source: &str) -> String {
    if !source.contains('&') {
        return source.to_owned();
    }
    let mut out = String::with_capacity(source.len());
    let mut rest = source;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let tail = &rest[at + 1..];
        let Some(end) = tail.find(';') else {
            out.push('&');
            rest = tail;
            continue;
        };
        match decode_entity(&tail[..end]) {
            Some(character) => out.push(character),
            None => {
                out.push('&');
                out.push_str(&tail[..end]);
                out.push(';');
            }
        }
        rest = &tail[end + 1..];
    }
    out.push_str(rest);
    out
}

fn decode_entity(name: &str) -> Option<char> {
    match name {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        "nbsp" => Some('\u{a0}'),
        _ => {
            let digits = name.strip_prefix('#')?;
            let value = match digits.strip_prefix(['x', 'X']) {
                Some(hexadecimal) => u32::from_str_radix(hexadecimal, 16).ok()?,
                None => digits.parse::<u32>().ok()?,
            };
            char::from_u32(value)
        }
    }
}

fn without_ignored(text: &str) -> String {
    text.chars()
        .filter(|character| !IGNORED_CHARACTERS.contains(character))
        .collect()
}

fn without_repeated_skin_tone(glyph: &str) -> String {
    let mut cleaned = String::with_capacity(glyph.len());
    let mut previous: Option<char> = None;
    let mut tone_seen = false;
    for character in glyph.chars() {
        let is_tone = SKIN_TONES.contains(&character);
        let stray = is_tone
            && previous.is_some_and(|previous| {
                SKIN_TONES.contains(&previous) || (tone_seen && !is_pictographic(previous))
            });
        if !stray {
            cleaned.push(character);
        }
        tone_seen |= is_tone;
        previous = Some(character);
    }
    cleaned
}

fn unicode_emoji(text: &str) -> Option<Vec<JumboEmoji>> {
    clusters(text)
        .iter()
        .map(|cluster| {
            is_emoji_grapheme(cluster).then(|| JumboEmoji {
                id: None,
                glyph: cluster.clone(),
            })
        })
        .collect()
}

fn clusters(text: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let mut previous: Option<char> = None;
    for character in text.chars() {
        let joins = match previous {
            None => false,
            Some(previous) if previous == ZERO_WIDTH_JOINER => true,
            Some(_) if is_pictographic(character) => false,
            Some(_) => is_joiner_or_modifier(character),
        };
        if joins && !found.is_empty() {
            let last = found.len() - 1;
            found[last].push(character);
        } else {
            found.push(character.to_string());
        }
        previous = Some(character);
    }
    found
}

fn is_joiner_or_modifier(character: char) -> bool {
    SKIN_TONES.contains(&character)
        || matches!(character, '\u{200d}' | '\u{fe0f}' | '\u{20e3}')
}

fn is_emoji_grapheme(grapheme: &str) -> bool {
    let mut characters = grapheme.chars();
    characters.next().is_some_and(is_pictographic)
        && characters.all(|character| {
            is_pictographic(character) || is_joiner_or_modifier(character)
        })
}

fn is_pictographic(character: char) -> bool {
    matches!(
        character,
        '\u{a9}'
            | '\u{ae}'
            | '\u{203c}'
            | '\u{2049}'
            | '\u{2122}'
            | '\u{2139}'
            | '\u{2194}'..='\u{21aa}'
            | '\u{231a}'..='\u{23ff}'
            | '\u{24c2}'
            | '\u{25aa}'..='\u{27bf}'
            | '\u{2934}'..='\u{2935}'
            | '\u{2b05}'..='\u{2b55}'
            | '\u{3030}'
            | '\u{303d}'
            | '\u{3297}'
            | '\u{3299}'
            | '\u{1f000}'..='\u{1f0ff}'
            | '\u{1f10d}'..='\u{1f1ad}'
            | '\u{1f201}'..='\u{1f3fa}'
            | '\u{1f400}'..='\u{1faff}'
    )
}
