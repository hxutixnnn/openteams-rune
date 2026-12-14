pub const MIN_QUERY_CHARS: usize = 2;
pub const MAX_CODE_CHARS: usize = 40;
pub const SMILEYS: [(&str, &str); 6] = [
    (":-)", "🙂"),
    (":)", "🙂"),
    (":(", "🙁"),
    (":D", "😄"),
    (";)", "😉"),
    ("<3", "❤️"),
];

pub fn opens_word(previous: Option<char>) -> bool {
    previous.is_none_or(|previous| previous.is_whitespace() || previous == '(')
}

pub fn is_code_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '-' | '+')
}

pub fn active_query(text: &str, cursor: usize) -> Option<(usize, usize, String)> {
    let (before, end) = prefix(text, cursor)?;
    let colon = before.rfind(':')?;
    let query = &before[colon + 1..];
    let first = query.chars().next()?;
    let length = query.chars().count();
    let opens = opens_word(before[..colon].chars().next_back())
        && (first.is_alphabetic() || matches!(first, '+' | '-'))
        && length >= MIN_QUERY_CHARS
        && length <= MAX_CODE_CHARS
        && query.chars().all(is_code_char)
        && query.chars().any(char::is_alphabetic);
    opens.then(|| (colon, end, query.to_owned()))
}

pub fn closing_code(text: &str, cursor: usize) -> Option<(usize, usize, String)> {
    let (before, end) = prefix(text, cursor)?;
    let head = before.strip_suffix(':')?;
    let colon = head.rfind(':')?;
    let code = &head[colon + 1..];
    let opens = opens_word(head[..colon].chars().next_back())
        && !code.is_empty()
        && code.chars().all(is_code_char);
    opens.then(|| (colon, end, code.to_owned()))
}

pub fn smiley_before_space(text: &str, cursor: usize) -> Option<(usize, usize, &'static str)> {
    let (before, _) = prefix(text, cursor)?;
    let end = before.trim_end().len();
    if end == before.len() {
        return None;
    }
    token_smiley(text, end)
}

pub fn trailing_smiley(text: &str) -> Option<(usize, usize, &'static str)> {
    token_smiley(text, text.trim_end().len())
}

pub fn lookup(code: &str) -> Option<&'static str> {
    crate::emoji::glyph_of(code)
}

fn prefix(text: &str, cursor: usize) -> Option<(&str, usize)> {
    if cursor > text.len() {
        return None;
    }
    let mut end = cursor;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    Some((&text[..end], end))
}

fn token_smiley(text: &str, end: usize) -> Option<(usize, usize, &'static str)> {
    let head = text.get(..end)?;
    let start = head
        .char_indices()
        .rev()
        .take_while(|&(_, character)| !character.is_whitespace())
        .last()
        .map(|(index, _)| index)?;
    let token = &head[start..];
    SMILEYS
        .iter()
        .find(|(smiley, _)| *smiley == token)
        .map(|(_, glyph)| (start, end, *glyph))
}
