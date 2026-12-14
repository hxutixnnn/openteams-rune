use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

use crate::cache::Cache;
use crate::client::{
    ReplyQuote, arrival_ms, delete_message, edit_message, escape_html, iso_now, send_message,
};
use crate::domain::{Mention, Message, Session};
use crate::html::plain_text;

pub const OUTBOX_FILE: &str = "outbox.json";
pub const MAX_ATTEMPTS: u32 = 4;
pub const RETRY_BACKOFF_MS: [i64; 3] = [2_000, 8_000, 30_000];
pub const DUPLICATE_WINDOW_MS: i64 = 5_000;
pub const RECENT_MESSAGES: usize = 30;

const PERMANENT_ERRORS: [&str; 4] = [
    "empty message",
    "message too large",
    "invalid reaction",
    "unsafe teams base url",
];

static ID_SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OutboxKind {
    Send,
    Edit,
    Delete,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OutboxState {
    Sending,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OutboxRecord {
    pub id: String,
    pub chat_id: String,
    pub kind: OutboxKind,
    pub message_id: String,
    pub text: String,
    pub arrival: String,
    pub reply: Option<ReplyQuote>,
    pub mentions: Vec<Mention>,
    pub state: OutboxState,
    pub attempts: u32,
    pub last_error: Option<String>,
    pub created_at: i64,
}

pub fn new_id(now_ms: i64) -> String {
    let sequence = ID_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let mut state = (now_ms.max(0) as u64)
        .wrapping_mul(0x9e3779b97f4a7c15)
        .wrapping_add((std::process::id() as u64).wrapping_mul(0x2545f4914f6cdd1d))
        .wrapping_add(sequence.wrapping_mul(0xd6e8feb86659fd93));
    if state == 0 {
        state = 0x9e3779b97f4a7c15;
    }
    let mut out = String::with_capacity(19);
    for index in 0..19 {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let mut digit = state % 10;
        if index == 0 && digit == 0 {
            digit = 1;
        }
        out.push(char::from_digit(digit as u32, 10).unwrap_or('0'));
    }
    out
}

pub fn load(cache: &Cache) -> Vec<OutboxRecord> {
    let mut records: Vec<OutboxRecord> = cache.load_json(OUTBOX_FILE).unwrap_or_default();
    records.sort_by(|left, right| before(left, right));
    records
}

pub fn save(cache: &Cache, records: &[OutboxRecord]) -> Result<(), String> {
    cache.save_json(OUTBOX_FILE, &records)
}

pub fn upsert(cache: &Cache, record: OutboxRecord) -> Result<(), OutboxRecord> {
    let mut records = load(cache);
    let stored_at = records.iter().position(|stored| stored.id == record.id);
    match stored_at {
        Some(index) => records[index] = record.clone(),
        None => records.push(record.clone()),
    }
    match save(cache, &records) {
        Ok(()) => Ok(()),
        Err(_) => Err(record),
    }
}

pub fn remove(cache: &Cache, id: &str) -> Result<(), String> {
    let mut records = load(cache);
    records.retain(|record| record.id != id);
    save(cache, &records)
}

pub fn mark_failed(cache: &Cache, id: &str, error: &str) -> Result<(), String> {
    let mut records = load(cache);
    for record in records.iter_mut().filter(|record| record.id == id) {
        record.state = OutboxState::Failed;
        record.last_error = Some(error.to_string());
    }
    save(cache, &records)
}

pub fn mark_attempt(cache: &Cache, id: &str) -> Result<(), String> {
    let mut records = load(cache);
    for record in records.iter_mut().filter(|record| record.id == id) {
        record.attempts = record.attempts.saturating_add(1);
    }
    save(cache, &records)
}

pub fn is_permanent(error: &str) -> bool {
    let lowered = error.to_lowercase();
    match http_status(&lowered) {
        Some(status) => (400..500).contains(&status) && !matches!(status, 401 | 403 | 408 | 429),
        None => PERMANENT_ERRORS.iter().any(|known| lowered.contains(known)),
    }
}

pub fn backoff_ms(attempts: u32) -> Option<i64> {
    if attempts >= MAX_ATTEMPTS {
        return None;
    }
    if attempts == 0 {
        return Some(0);
    }
    RETRY_BACKOFF_MS.get(attempts as usize - 1).copied()
}

pub fn duplicate_message_id(
    record: &OutboxRecord,
    messages: &[Message],
    own_sender_id: &str,
) -> Option<String> {
    if record.kind != OutboxKind::Send {
        return None;
    }
    let wanted = comparable(&record.text);
    if wanted.is_empty() {
        return None;
    }
    let since = record.created_at - DUPLICATE_WINDOW_MS;
    let mut recent: Vec<(i64, &Message)> = messages
        .iter()
        .map(|message| (arrival_of(message), message))
        .collect();
    recent.sort_by(|left, right| right.0.cmp(&left.0));
    recent
        .into_iter()
        .take(RECENT_MESSAGES)
        .find(|(arrival, message)| {
            !message.sender_id.is_empty()
                && message.sender_id == own_sender_id
                && !is_deleted(message)
                && *arrival >= since
                && comparable(&plain_text(&message.html)) == wanted
        })
        .map(|(_, message)| message.id.clone())
}

pub fn deliver(session: &Session, record: &OutboxRecord) -> Result<(), String> {
    match record.kind {
        OutboxKind::Send => send_message(
            session,
            &record.chat_id,
            &record.text,
            record.reply.as_ref(),
            &record.mentions,
        )
        .map(|_| ()),
        OutboxKind::Edit => {
            let message = Message {
                id: record.message_id.clone(),
                chat_id: record.chat_id.clone(),
                sender_name: session.display_name.clone(),
                sender_id: format!("8:orgid:{}", session.account_id),
                html: String::new(),
                arrival: record.arrival.clone(),
                client_message_id: None,
                reactions: Vec::new(),
                links: Vec::new(),
                mentions_me: false,
                mentions: Vec::new(),
                reply_to: None,
                attachments: Vec::new(),
                pinned: false,
                compose_time: record.arrival.clone(),
                delivery: String::new(),
                properties: None,
            };
            edit_message(session, &record.chat_id, &message, &record.text)
        }
        OutboxKind::Delete => delete_message(session, &record.chat_id, &record.message_id),
    }
}

pub fn pending_messages(
    records: &[OutboxRecord],
    chat_id: &str,
    session: &Session,
) -> Vec<Message> {
    let sender_id = format!("8:orgid:{}", session.account_id);
    let arrival = iso_now();
    let mut pending: Vec<&OutboxRecord> = records
        .iter()
        .filter(|record| record.kind == OutboxKind::Send && record.chat_id == chat_id)
        .collect();
    pending.sort_by(|left, right| before(left, right));
    pending
        .into_iter()
        .map(|record| Message {
            id: format!("outbox{}", record.id),
            chat_id: record.chat_id.clone(),
            sender_name: session.display_name.clone(),
            sender_id: sender_id.clone(),
            html: paragraphs(&record.text),
            arrival: arrival.clone(),
            client_message_id: None,
            reactions: Vec::new(),
            links: Vec::new(),
            mentions_me: false,
            mentions: Vec::new(),
            reply_to: None,
            attachments: Vec::new(),
            pinned: false,
            delivery: match record.state {
                OutboxState::Sending => "sending".to_string(),
                OutboxState::Failed => "failed".to_string(),
            },
            compose_time: arrival.clone(),
            properties: None,
        })
        .collect()
}

fn before(left: &OutboxRecord, right: &OutboxRecord) -> std::cmp::Ordering {
    left.created_at
        .cmp(&right.created_at)
        .then_with(|| left.id.cmp(&right.id))
}

fn paragraphs(text: &str) -> String {
    text.split('\n')
        .map(|line| format!("<p>{}</p>", escape_html(line)))
        .collect()
}

fn arrival_of(message: &Message) -> i64 {
    arrival_ms(&message.arrival).map_or(0, |ms| ms as i64)
}

fn is_deleted(message: &Message) -> bool {
    message
        .properties
        .as_deref()
        .is_some_and(|properties| properties.contains("deletetime"))
}

fn comparable(text: &str) -> String {
    text.chars()
        .filter(|character| character.is_alphanumeric())
        .flat_map(|character| character.to_lowercase())
        .collect()
}

fn http_status(lowered: &str) -> Option<u16> {
    let mut rest = lowered;
    while let Some(at) = rest.find("http") {
        let digits: String = rest[at + 4..]
            .trim_start()
            .chars()
            .take_while(|character| character.is_ascii_digit())
            .collect();
        if digits.len() == 3 {
            if let Ok(status) = digits.parse::<u16>() {
                return Some(status);
            }
        }
        rest = &rest[at + 4..];
    }
    None
}
