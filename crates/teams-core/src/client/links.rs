use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use serde_json::Value;
use url::Url;

const SAFE: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'.').remove(b'_').remove(b'~');
const ORIGIN: &str = "https://teams.microsoft.com";
const HOST: &str = "teams.microsoft.com";
const CONTEXT: &str = r#"{"contextType":"chat"}"#;
const MAX_ID: usize = 512;
const MAX_URL: usize = 2048;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TeamsLink {
    Chat { chat_id: String },
    Message { chat_id: String, message_id: String },
    Channel { team_id: String, channel_id: String },
    MeetingJoin { url: String },
    MeetingCreate { url: String },
    App { app_id: String, entity_id: Option<String>, url: String },
}

fn valid(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_ID
        && !id.chars().any(|c| c.is_control() || c.is_whitespace() || c == '/')
}

fn valid_part(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_ID
        && !id.chars().any(|c| c.is_control() || c.is_whitespace())
}

fn encode(text: &str) -> String {
    utf8_percent_encode(text, SAFE).to_string()
}

fn decode(segment: &str) -> Option<String> {
    percent_decode_str(segment).decode_utf8().ok().map(|text| text.into_owned())
}

fn percent_valid(value: &str) -> bool {
    let bytes = value.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            if index + 2 >= bytes.len() || !bytes[index + 1].is_ascii_hexdigit() || !bytes[index + 2].is_ascii_hexdigit() {
                return false;
            }
            index += 3;
        } else {
            index += 1;
        }
    }
    true
}

fn https(input: &str) -> Option<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_URL {
        return None;
    }
    let rest = trimmed.get(..8).filter(|prefix| prefix.eq_ignore_ascii_case("msteams:")).map(|_| &trimmed[8..]);
    match rest {
        Some(rest) => {
            let rest = rest.strip_prefix("//").unwrap_or(rest);
            let rest = strip_host(rest);
            let rest = rest.strip_prefix('/').unwrap_or(rest);
            if rest.is_empty() || rest.starts_with('/') {
                return None;
            }
            Some(format!("{ORIGIN}/{rest}"))
        }
        None => Some(trimmed.to_string()),
    }
}

fn strip_host(rest: &str) -> &str {
    if rest.len() >= HOST.len() && rest[..HOST.len()].eq_ignore_ascii_case(HOST) {
        &rest[HOST.len()..]
    } else {
        rest
    }
}

fn chat_context(url: &Url) -> bool {
    let Some((_, context)) = url.query_pairs().find(|(key, _)| key == "context") else {
        return false;
    };
    serde_json::from_str::<Value>(&context)
        .ok()
        .and_then(|value| value.get("contextType").and_then(|kind| kind.as_str()).map(|kind| kind == "chat"))
        .unwrap_or(false)
}

fn canonical(url: &Url) -> Option<String> {
    if url.scheme() != "https"
        || !url.host_str()?.eq_ignore_ascii_case(HOST)
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
        || url.fragment().is_some()
        || !percent_valid(url.path())
        || url.query().is_some_and(|query| !percent_valid(query))
    {
        return None;
    }
    let mut out = url.clone();
    out.set_fragment(None);
    let text = out.to_string();
    (text.len() <= MAX_URL && text.starts_with("https://teams.microsoft.com/l/")).then_some(text)
}

pub fn phone_uri(input: &str) -> Result<String, &'static str> {
    phone_digits(input).map(|digits| format!("tel:+{digits}"))
}

pub fn sms_uri(input: &str) -> Result<String, &'static str> {
    phone_digits(input).map(|digits| format!("sms:+{digits}"))
}

fn phone_digits(input: &str) -> Result<String, &'static str> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err("Enter a phone number.");
    }
    if !trimmed.chars().all(|c| c.is_ascii_digit() || matches!(c, '+' | '-' | '(' | ')' | '.' | ' ')) {
        return Err("Enter a valid phone number.");
    }
    if !trimmed.starts_with('+') || trimmed[1..].contains('+') {
        return Err("Start the number with + and the country code.");
    }
    let digits: String = trimmed.chars().filter(|c| c.is_ascii_digit()).collect();
    if !(7..=15).contains(&digits.len()) {
        return Err("Enter a phone number with 7 to 15 digits.");
    }
    Ok(digits)
}

impl TeamsLink {
    pub fn message_url(chat_id: &str, message_id: &str) -> Option<String> {
        if !valid(chat_id) || !valid(message_id) {
            return None;
        }
        Some(format!("{ORIGIN}/l/message/{}/{}?context={}", encode(chat_id), encode(message_id), encode(CONTEXT)))
    }

    pub fn chat_url(chat_id: &str) -> Option<String> {
        valid(chat_id).then(|| format!("{ORIGIN}/l/chat/{}/conversations", encode(chat_id)))
    }

    pub fn destination(&self) -> &'static str {
        match self {
            Self::Chat { .. } => "Chat",
            Self::Message { .. } => "Message",
            Self::Channel { .. } => "Channel",
            Self::MeetingJoin { .. } => "Meeting join",
            Self::MeetingCreate { .. } => "Meeting creation",
            Self::App { entity_id: Some(_), .. } => "Entity link",
            Self::App { entity_id: None, .. } => "App link",
        }
    }

    pub fn handoff_url(&self) -> Option<&str> {
        match self {
            Self::MeetingJoin { url } | Self::MeetingCreate { url } | Self::App { url, .. } => Some(url),
            _ => None,
        }
    }

    pub fn parse(input: &str) -> Option<Self> {
        let raw = https(input)?;
        let url = Url::parse(&raw).ok()?;
        let canonical = canonical(&url)?;
        let path: Vec<String> = url.path_segments()?.map(decode).collect::<Option<Vec<String>>>()?;
        let parts: Vec<&str> = path.iter().map(String::as_str).collect();
        match parts.as_slice() {
            ["l", "meeting", "new"] => Some(Self::MeetingCreate { url: canonical }),
            ["l", "app", app_id] if valid(app_id) => {
                Some(Self::App { app_id: app_id.to_string(), entity_id: None, url: canonical })
            }
            ["l", kind, chat, tail] if valid(chat) => match *kind {
                "chat" if *tail == "conversations" => Some(Self::Chat { chat_id: chat.to_string() }),
                "message" if chat_context(&url) && valid(tail) => {
                    Some(Self::Message { chat_id: chat.to_string(), message_id: tail.to_string() })
                }
                "channel" if !tail.is_empty() => {
                    let team_id = url.query_pairs().find(|(key, _)| key == "groupId")
                        .map(|(_, value)| value.into_owned())
                        .filter(|value| valid(value))?;
                    Some(Self::Channel { team_id, channel_id: chat.to_string() })
                }
                "meetup-join" if *tail == "0" => Some(Self::MeetingJoin { url: canonical }),
                "entity" if valid_part(tail) => {
                    Some(Self::App { app_id: chat.to_string(), entity_id: Some(tail.to_string()), url: canonical })
                }
                _ => None,
            },
            _ => None,
        }
    }
}
