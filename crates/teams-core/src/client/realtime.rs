use std::fs::File;
use std::io::{BufRead, BufReader, ErrorKind};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::Path;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Message, WebSocket};

use super::{arrival_ms, deleted, importance::{acknowledged, timestamp}, media_discovery, now_ms, props_json, write_synthetic_outbound};
use crate::domain::{Importance, Session};

const HOST: &str = "go.trouter.teams.microsoft.com";
const REGISTRAR: &str = "https://teams.microsoft.com/registrar/prod/v3/registrations";
pub(super) const VERSION: &str = "1415/26113008715";
const PING: Duration = Duration::from_secs(40);
const TIMEOUT: Duration = Duration::from_secs(20);

pub enum Event {
    Connected,
    Drafts,
    DeliveredDraft { chat: String, id: String },
    Disconnected,
    Refresh(Option<String>),
    Settings,
    Thread(Option<String>),
    Incoming { chat: String, id: String, sender: String, sender_id: String, preview: String, kind: String },
    Presence { person_id: String, availability: String },
    Urgent { chat: String, id: String, at: Option<u64> },
    ClearUrgent { chat: String, id: String },
    ReadByMe { chat: String, through: u64 },
    Typing { chat: String, who: Option<String> },
    Read { chat: String, through: u64 },
}

pub struct Listener {
    pub events: Receiver<Event>,
    pub endpoint: String,
    _stop: Sender<()>,
}

pub(super) fn uuid() -> Option<String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).ok()?;
    bytes[6] = bytes[6] & 15 | 64;
    bytes[8] = bytes[8] & 63 | 128;
    let id = format!("{:032x}", u128::from_be_bytes(bytes));
    Some(format!("{}-{}-{}-{}-{}", &id[..8], &id[8..12], &id[12..16], &id[16..20], &id[20..]))
}

fn host(url: &str) -> Option<&str> {
    let host = url.strip_prefix("wss://").or_else(|| url.strip_prefix("https://"))?.split('/').next()?;
    (host.ends_with(".trouter.teams.microsoft.com")
        && host.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))).then_some(host)
}

fn endpoints(session: &Session) -> (String, String) {
    let discovery = media_discovery(&session.directory_token).unwrap_or_default();
    let routes = &discovery["regionGtms"];
    let trouter = routes["calling_trouterUrl"].as_str().and_then(host).unwrap_or(HOST);
    let registrar = routes["calling_registrarUrl"].as_str().map(|url| url.trim_end_matches('/'))
        .filter(|url| url.starts_with("https://teams.microsoft.com/registrar/") && url.ends_with("/registrations"))
        .unwrap_or(REGISTRAR);
    (trouter.into(), registrar.into())
}

type Socket = WebSocket<MaybeTlsStream<TcpStream>>;

fn connect(host: &str, url: &str) -> Option<Socket> {
    let tcp = (host, 443).to_socket_addrs().ok()?.find_map(|addr| TcpStream::connect_timeout(&addr, TIMEOUT).ok())?;
    tcp.set_read_timeout(Some(TIMEOUT)).ok()?;
    tcp.set_write_timeout(Some(TIMEOUT)).ok()?;
    let (ws, _) = tungstenite::client_tls(url, tcp).ok()?;
    let MaybeTlsStream::Rustls(stream) = ws.get_ref() else { return None };
    stream.get_ref().set_read_timeout(Some(Duration::from_millis(500))).ok()?;
    Some(ws)
}

struct Worker {
    session: Session,
    endpoint: String,
    registrar: String,
    events: Sender<Event>,
    stop: Receiver<()>,
    script: Option<BufReader<File>>,
}

enum Frame {
    Data(String),
    Idle,
    Closed,
}

impl Worker {
    fn record(&self, value: Value) {
        if let Some(path) = std::env::var_os("OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND") {
            write_synthetic_outbound(&path, &value);
        }
    }

    fn frame(&mut self, socket: &mut Option<Socket>) -> Frame {
        if let Some(script) = &mut self.script {
            let mut line = String::new();
            return match script.read_line(&mut line) {
                Ok(0) => {
                    std::thread::sleep(Duration::from_millis(20));
                    Frame::Idle
                }
                Ok(_) => Frame::Data(line.trim_end().to_owned()),
                Err(_) => Frame::Closed,
            };
        }
        let Some(socket) = socket else { return Frame::Closed };
        match socket.read() {
            Ok(Message::Text(text)) => Frame::Data(text.to_string()),
            Ok(Message::Close(_)) => Frame::Closed,
            Ok(_) => Frame::Idle,
            Err(tungstenite::Error::Io(e)) if matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock) => Frame::Idle,
            Err(_) => Frame::Closed,
        }
    }

    fn send(&self, socket: &mut Option<Socket>, text: String) -> Option<()> {
        if let Some(ws) = socket {
            ws.send(Message::Text(text.into())).ok()
        } else {
            self.record(json!({"type":"trouter_frame","frame":text}));
            Some(())
        }
    }

    fn register(&self, url: &str, ttl: u64) -> Option<()> {
        let body = json!({
            "clientDescription":{"appId":"TeamsCDLWebWorker","aesKey":"","languageId":"en-US","platform":"safari",
                "templateKey":"TeamsCDLWebWorker_2.7","platformUIVersion":VERSION},
            "registrationId":self.endpoint,"nodeId":"","transports":{"TROUTER":[{"context":"","path":url,"ttl":ttl}]}
        });
        if self.script.is_some() {
            self.record(json!({"type":"trouter_register","method":"POST","url":self.registrar,"body":body}));
            return Some(());
        }
        let agent = ureq::Agent::new_with_config(ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(10))).max_redirects(0).build());
        let response = agent.post(&self.registrar)
            .header("Authorization", format!("Bearer {}", self.session.messaging_token))
            .header("X-MS-Migration", "True").header("X-Ms-Test-User", "False")
            .header("Accept", "application/json, text/javascript").header("Content-Type", "application/json")
            .send_json(body).ok()?;
        response.status().is_success().then_some(())
    }

    fn request(&self, body: &str, path: &str) -> Option<String> {
        let start = Instant::now();
        let request: Value = serde_json::from_str(body).ok()?;
        let id = request["id"].as_u64().or_else(|| request["id"].as_str()?.parse().ok())?;
        let short = request["url"].as_str().and_then(|url| url.strip_prefix(path))
            .or_else(|| request["shortUrl"].as_str()).unwrap_or_default().trim_start_matches('/');
        let mut headers = json!({});
        let status = if short == "tpsUpdate" {
            let event = request["body"].as_str().and_then(|s| serde_json::from_str::<Value>(s).ok());
            if event.as_ref().is_some_and(|v| v["eventType"] == "ConversationFolderScenario") {
                self.events.send(Event::Settings).ok()?;
                200
            } else { 404 }
        } else if !short.starts_with("messaging") {
            headers["Trouter-Responder"] = json!("ClientLib");
            404
        } else if let Some(event) = request["body"].as_str().and_then(|s| serde_json::from_str::<Value>(s).ok()) {
            if let Some(event) = notification(&event, &self.session.account_id) {
                self.events.send(event).ok()?;
            }
            200
        } else {
            400
        };
        for key in ["trouter-request", "trouter-is-broadcast"] {
            if let Some(value) = request["headers"][key].as_str() {
                headers[key] = json!(value);
            }
        }
        if let Some(cv) = request["headers"]["MS-CV"].as_str() {
            headers["MS-CV"] = json!(format!("{cv}.0"));
        }
        headers["trouter-client"] = json!(json!({"cd":start.elapsed().as_millis()}).to_string());
        let reply = json!({"id":id,"status":status,"headers":headers,"body":""});
        Some(format!("3:::{reply}"))
    }

    fn listen(&mut self, server: &str, attempt: u64, correlation: &str, started: i64) -> Option<String> {
        let client = json!({"cv":"2026.47.01.1","ua":"TeamsCDL","hr":"","v":VERSION});
        let info = super::esc(&client.to_string()).replace("%3A", ":").replace("%2C", ",").replace("%2F", "/");
        let url = format!("wss://{server}/v4/c?tc={info}&timeout=40&epid={}&ccid=&cor_id={correlation}&con_num={started}_{attempt}", self.endpoint);
        let mut socket = if self.script.is_some() {
            self.record(json!({"type":"trouter_connect","url":url}));
            None
        } else {
            Some(connect(server, &url)?)
        };
        let mut path = None;
        let mut deadline = Instant::now() + TIMEOUT;
        let mut authenticated = false;
        let mut ping_at = Instant::now() + PING;
        let mut ping_id = 0;
        let mut waiting = None;
        while self.stop.try_recv() == Err(std::sync::mpsc::TryRecvError::Empty) && Instant::now() < deadline {
            if waiting.is_some_and(|due| Instant::now() >= due) {
                return None;
            }
            if path.is_some() && waiting.is_none() && Instant::now() >= ping_at {
                ping_id += 1;
                self.send(&mut socket, format!(r#"5:{ping_id}+::{{"name":"ping"}}"#))?;
                waiting = Some(Instant::now() + Duration::from_secs(5));
                ping_at = Instant::now() + PING;
            }
            let text = match self.frame(&mut socket) {
                Frame::Idle => continue,
                Frame::Closed => return None,
                Frame::Data(text) => text,
            };
            let mut parts = text.splitn(4, ':');
            let kind = parts.next()?;
            let ack = parts.next()?;
            let _namespace = parts.next()?;
            let data = parts.next().unwrap_or_default();
            if !ack.is_empty() && !ack.ends_with('+') {
                self.send(&mut socket, format!("6:::{ack}"))?;
            }
            match kind {
                "1" if !authenticated => {
                    let token = if self.script.is_some() { "<synthetic>" } else { &self.session.messaging_token };
                    let auth = json!({"name":"user.authenticate","args":[{"headers":{
                        "X-Ms-Test-User":"False","X-MS-Migration":"True","Authorization":format!("Bearer {token}")
                    }}]});
                    self.send(&mut socket, format!("5:::{auth}"))?;
                    authenticated = true;
                }
                "2" => self.send(&mut socket, "2::".into())?,
                "3" => {
                    let reply = self.request(data, path.as_deref()?)?;
                    self.send(&mut socket, reply)?;
                    ping_at = Instant::now();
                }
                "5" => {
                    let event: Value = serde_json::from_str(data).ok()?;
                    let arg = &event["args"][0];
                    match event["name"].as_str()? {
                        "trouter.connected" if authenticated && path.is_none() => {
                            let surl = arg["surl"].as_str()?;
                            let (_, route) = surl.strip_prefix("https://")?.split_once('/')?;
                            let ttl = arg["ttl"].as_u64().or_else(|| arg["ttl"].as_str()?.parse().ok())?.min(86400);
                            if ttl == 0 || route.is_empty() { return None; }
                            self.register(surl, ttl)?;
                            path = Some(format!("/{route}"));
                            deadline = Instant::now() + Duration::from_secs(ttl.saturating_sub(30).max(ttl / 2));
                            self.events.send(Event::Connected).ok()?;
                        }
                        "trouter.reconnect" if arg["target"] == "host" => return host(arg["url"].as_str()?).map(str::to_owned),
                        "trouter.reconnect" => return None,
                        "trouter.message_loss" => self.events.send(Event::Refresh(None)).ok()?,
                        _ => {}
                    }
                }
                "6" if data.split('+').next()?.parse::<u64>().ok()? == ping_id => waiting = None,
                "0" | "7" => return None,
                _ => {}
            }
        }
        None
    }
}

pub fn start(session: Session, synthetic: Option<&Path>) -> Option<Listener> {
    let script = match synthetic {
        Some(dir) => Some(BufReader::new(File::open(dir.join("realtime.frames")).ok()?)),
        None if session.messaging_token.is_empty() => return None,
        None => None,
    };
    let (send, events) = channel();
    let (stop, cancel) = channel();
    let endpoint = uuid()?;
    let listener = Listener { events, endpoint: endpoint.clone(), _stop: stop };
    let correlation = uuid()?;
    std::thread::spawn(move || {
        let (default, registrar) = if script.is_some() { (HOST.to_string(), REGISTRAR.to_string()) } else { endpoints(&session) };
        let mut worker = Worker { session, endpoint, registrar, events: send, stop: cancel, script };
        let mut server = default.clone();
        let started = now_ms();
        let mut delay = 1;
        for attempt in 1.. {
            let since = Instant::now();
            let redirect = worker.listen(&server, attempt, &correlation, started);
            if worker.events.send(Event::Disconnected).is_err() { break; }
            if since.elapsed() >= PING || worker.script.is_some() { delay = 1; }
            if let Some(target) = redirect && server == default && target != server {
                server = target;
                continue;
            }
            server.clone_from(&default);
            if !matches!(worker.stop.recv_timeout(Duration::from_secs(delay)), Err(std::sync::mpsc::RecvTimeoutError::Timeout)) {
                break;
            }
            delay = (delay * 2).min(300);
        }
    });
    Some(listener)
}

fn notification(event: &Value, account: &str) -> Option<Event> {
    let resource = &event["resource"];
    let resource_type = event["resourceType"].as_str()?;
    if resource_type == "PresenceUpdate" {
        let person_id = resource["mri"].as_str()
            .or_else(|| resource["user"].as_str())
            .or_else(|| resource["id"].as_str())?;
        let availability = resource["availability"].as_str()
            .or_else(|| resource["presence"]["availability"].as_str())?;
        if person_id.is_empty() || availability.is_empty() {
            return None;
        }
        return Some(Event::Presence {
            person_id: person_id.to_string(),
            availability: availability.to_string(),
        });
    }
    match resource_type {
        "NewDraft" | "UpdateDraft" | "DeleteDraft" => return Some(Event::Drafts),
        "ConversationUpdate" | "ThreadUpdate" | "ThreadPropertyUpdate" => {
            return Some(Event::Thread(resource["id"].as_str().map(str::to_owned)));
        }
        "NewMessage" | "MessageUpdate" | "PartialMessageUpdate" => {}
        _ => return None,
    }
    let id = resource["conversationid"].as_str()
        .or_else(|| resource["conversationLink"].as_str()?.rsplit('/').next())?;
    let chat = percent_encoding::percent_decode_str(id).decode_utf8().ok()?.split(';').next()?.to_string();
    let sender = resource["from"].as_str().unwrap_or_default().rsplit('/').next().unwrap_or_default();
    let mine = |id: &str| id.strip_prefix("8:orgid:").unwrap_or(id).eq_ignore_ascii_case(account);
    let props = &resource["properties"];
    if chat == "48:notifications" {
        let activity = props_json(&props["activity"])?;
        if activity["activityType"] != "priority" || activity["sourceUserId"].as_str().is_some_and(mine)
            || activity["targetUserId"].as_str().is_some_and(|id| !mine(id)) {
            return None;
        }
        let chat = activity["sourceThreadId"].as_str()?.to_owned();
        let id = activity["sourceMessageId"].as_str()?.to_owned();
        if activity["isRead"] == true || deleted(props) { return Some(Event::ClearUrgent { chat, id }); }
        let at = arrival_ms(&id).or_else(|| timestamp(&activity["activityTimestamp"]));
        return Some(Event::Urgent { chat, id, at });
    }
    if let Some(id) = resource["id"].as_str() {
        if event["resourceType"] == "NewMessage" && mine(sender)
            && let Some(draft) = props["draftId"].as_str().filter(|draft| !draft.is_empty() && *draft != id) {
            return Some(Event::DeliveredDraft { chat, id: draft.to_owned() });
        }
        if deleted(props) || acknowledged(props, account) {
            return Some(Event::ClearUrgent { chat, id: id.to_owned() });
        }
        if Importance::parse(&props["importance"]) == Importance::Urgent && !sender.is_empty() && !mine(sender)
            && event["resourceType"] == "NewMessage" {
            let at = timestamp(&resource["originalarrivaltime"]).or_else(|| arrival_ms(id));
            return Some(Event::Urgent { chat, id: id.to_owned(), at });
        }
    }
    if matches!(resource_type, "MessageUpdate" | "PartialMessageUpdate") {
        let has_reactions = props_json(&props["emotions"]).and_then(|value| value.as_array().cloned())
            .is_some_and(|items| !items.is_empty())
            || props["emotions"].as_array().is_some_and(|items| !items.is_empty());
        if has_reactions && let Some(id) = resource["id"].as_str() {
            return Some(Event::Incoming {
                chat,
                id: id.to_owned(),
                sender: String::new(),
                sender_id: String::new(),
                preview: "Reacted to a message".to_string(),
                kind: "reaction".to_string(),
            });
        }
    }
    match resource["messagetype"].as_str().unwrap_or_default() {
        "Control/Typing" | "Control/ClearTyping" if mine(sender) => None,
        "Control/Typing" => Some(Event::Typing { chat, who: Some(resource["imdisplayname"].as_str()?.to_string()) }),
        "Control/ClearTyping" => Some(Event::Typing { chat, who: None }),
        "ThreadActivity/MemberConsumptionHorizonUpdate" => {
            let payload: Value = serde_json::from_str(resource["content"].as_str()?).ok()?;
            let own = mine(payload["user"].as_str()?);
            let horizon = &payload["consumptionhorizon"];
            let through = horizon.as_str().and_then(|value| arrival_ms(value.split(';').next()?)).or_else(|| horizon.as_u64())?;
            if own { Some(Event::ReadByMe { chat, through }) } else { Some(Event::Read { chat, through }) }
        }
        "ThreadActivity/PinnedItemsUpdate" => Some(Event::Thread(Some(chat))),
        "Text" | "RichText/Html" if resource_type == "NewMessage" && !sender.is_empty() && !mine(sender) => {
            let preview = crate::html::one_line(&crate::html::plain_text(resource["content"].as_str().unwrap_or_default()))
                .chars().take(120).collect();
            let mentions = props_json(&props["mentions"]).and_then(|value| value.as_array().cloned()).unwrap_or_default();
            let own = format!("8:orgid:{account}");
            let mention_me = mentions.iter().any(|entry| {
                let mri = entry["mri"].as_str().or_else(|| entry["id"].as_str()).unwrap_or_default();
                mri.eq_ignore_ascii_case(&own) || mri.eq_ignore_ascii_case(account)
            });
            let reply = props["qtdMsgs"].as_str().is_some_and(|value| !value.is_empty())
                || props["qtdMsgs"].is_array();
            let kind = if mention_me { "mention" } else if reply { "reply" } else { "message" };
            Some(Event::Incoming {
                chat,
                id: resource["id"].as_str().unwrap_or_default().to_owned(),
                sender: resource["imdisplayname"].as_str().unwrap_or("Someone").to_owned(),
                sender_id: sender.to_string(),
                preview,
                kind: kind.to_string(),
            })
        }
        _ => Some(Event::Refresh(Some(chat))),
    }
}
