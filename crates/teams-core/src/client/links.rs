use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use serde_json::Value;
use url::Url;

const SAFE: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'.').remove(b'_').remove(b'~');
const ORIGIN: &str = "https://teams.microsoft.com";
const CONTEXT: &str = r#"{"contextType":"chat"}"#;
const MAX_ID: usize = 512;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TeamsLink {
    Chat { chat_id: String },
    Message { chat_id: String, message_id: String },
    Channel { team_id: String, channel_id: String },
}

fn valid(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_ID
        && !id.chars().any(|c| c.is_control() || c.is_whitespace() || c == '/')
}

fn encode(text: &str) -> String {
    utf8_percent_encode(text, SAFE).to_string()
}

fn decode(segment: &str) -> Option<String> {
    percent_decode_str(segment).decode_utf8().ok().map(|text| text.into_owned())
}

fn https(input: &str) -> Option<String> {
    let trimmed = input.trim();
    let rest = trimmed.strip_prefix("msteams:").or_else(|| {
        let (scheme, rest) = trimmed.split_once(':')?;
        scheme.eq_ignore_ascii_case("msteams").then_some(rest)
    });
    match rest {
        Some(rest) => Some(format!("{ORIGIN}/{}", rest.strip_prefix("//").or_else(|| rest.strip_prefix('/'))?)),
        None => Some(trimmed.to_string()),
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

    pub fn parse(input: &str) -> Option<Self> {
        let url = Url::parse(&https(input)?).ok()?;
        if url.scheme() != "https" || !url.host_str()?.eq_ignore_ascii_case("teams.microsoft.com") {
            return None;
        }
        let path: Vec<String> = url.path_segments()?.map(decode).collect::<Option<Vec<String>>>()?;
        let [root, kind, chat, tail] = path.as_slice() else { return None };
        if root != "l" || !valid(chat) {
            return None;
        }
        match (kind.as_str(), tail.as_str()) {
            ("chat", "conversations") => Some(Self::Chat { chat_id: chat.clone() }),
            ("message", message) if chat_context(&url) && valid(message) => {
                Some(Self::Message { chat_id: chat.clone(), message_id: message.to_string() })
            }
            ("channel", _) if !tail.is_empty() => {
                let team_id = url.query_pairs().find(|(key, _)| key == "groupId")
                    .map(|(_, value)| value.into_owned())
                    .filter(|value| valid(value))?;
                Some(Self::Channel { team_id, channel_id: chat.clone() })
            }
            _ => None,
        }
    }
}
