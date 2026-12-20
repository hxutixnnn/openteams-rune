use std::path::Path;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use url::Url;

use super::{media::media_discovery_with, props_json, realtime::uuid, write_synthetic_outbound};
use crate::domain::Session;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Card {
    pub title: Option<String>,
    pub description: Option<String>,
    pub thumbnail: Option<String>,
    pub thumbnail_meta: Option<Value>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Status {
    Pending(#[serde(skip)] Arc<OnceLock<Option<Card>>>),
    Ready(Card),
    Removed(Option<Card>),
    Unavailable,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Preview {
    pub url: String,
    pub status: Status,
}

pub fn web_url(raw: &str) -> Option<Url> {
    if raw.len() > 8192 || raw.contains(['\\', '<', '>', '"', '`']) || raw.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    let (scheme, rest) = raw.split_once("://")?;
    if rest.starts_with(['/', '?', '#']) || scheme.contains(':') { return None; }
    let url = Url::parse(raw).ok()?;
    (matches!(url.scheme(), "http" | "https") && url.has_host() && url.username().is_empty()
        && url.password().is_none()).then_some(url)
}

fn proxy(url: &Url) -> bool {
    url.scheme() == "https" && url.port().is_none() && url.host_str().is_some_and(|host|
        host == "urlp.asm.skype.com" || host == "urlp.sfbassets.com" || host.ends_with(".asyncgw.teams.microsoft.com"))
}

fn thumbnail_url(raw: &str) -> bool {
    web_url(raw).is_some_and(|url| proxy(&url)
        && matches!(url.path(), "/v1/url/content" | "/urlp/v1/url/content" | "/v1/url/image/Favicon" | "/urlp/v1/url/image/Favicon")
        && url.query().is_some() && url.fragment().is_none())
}

fn string(value: &Value) -> Option<String> {
    value.as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned)
}

fn card(data: &Value, image: &str, meta: Option<&str>) -> Option<Card> {
    let title = string(&data["title"]);
    let description = string(&data["description"]);
    let thumbnail = string(&data[image]).filter(|src| thumbnail_url(src));
    if [title.is_some(), description.is_some(), thumbnail.is_some()].into_iter().filter(|present| *present).count() < 2 {
        return None;
    }
    let thumbnail_meta = meta.and_then(|key| data.get(key)).filter(|m| m["width"].is_number() && m["height"].is_number())
        .map(|m| json!({"width":m["width"],"height":m["height"]}));
    Some(Card { title, description, thumbnail, thumbnail_meta })
}

impl Preview {
    pub fn pending(url: String) -> Self {
        Self { url, status: Status::Pending(Default::default()) }
    }

    pub fn resolve(&mut self, session: &Session, synthetic: Option<&Path>) {
        if let Status::Pending(result) = &self.status {
            let value = result.get_or_init(|| lookup(session, &self.url, synthetic));
            self.status = value.clone().map_or(Status::Unavailable, Status::Ready);
        }
    }

    pub fn received(properties: &str) -> Option<Self> {
        let props: Value = serde_json::from_str(properties).ok()?;
        let modern = props.get("urlpreviews").is_some_and(|v| !v.is_null());
        let raw = &props[if modern { "urlpreviews" } else { "links" }];
        let list = props_json(raw)?;
        let item = list.as_array()?.iter().find(|entry| entry.get("fileShareUrlMeta").is_none() && entry.get("recapSharingLinkMeta").is_none())?;
        let source = if modern { &item["value"] } else { item };
        let url = string(&source["url"])?;
        web_url(&url)?;
        let status = if modern {
            if string(&source["thumbnail"]).is_none() { return None; }
            Status::Ready(card(source, "thumbnail", Some("thumbnail_meta"))?)
        } else {
            let preview = card(&item["preview"], "previewurl", Some("previewmeta"));
            if item["previewenabled"] == true { Status::Ready(preview?) } else { Status::Removed(preview) }
        };
        Some(Self { url, status })
    }

    fn link(&self) -> Option<Value> {
        let mut preview = json!({});
        match &self.status {
            Status::Ready(c) | Status::Removed(Some(c)) => {
                if let Some(url) = &c.thumbnail { preview["previewurl"] = json!(url); }
                if let Some(meta) = &c.thumbnail_meta { preview["previewmeta"] = meta.clone(); }
                if let Some(title) = &c.title { preview["title"] = json!(title); }
                if let Some(description) = &c.description { preview["description"] = json!(description); }
            }
            Status::Removed(None) => {}
            _ => return None,
        }
        Some(json!({"@type":"http://schema.skype.com/HyperLink","itemid":"0","url":self.url,
            "previewenabled":matches!(self.status, Status::Ready(_)),"preview":preview}))
    }
}

pub(crate) fn links(preview: Option<&Preview>) -> String {
    Value::Array(preview.and_then(Preview::link).into_iter().collect()).to_string()
}

pub(super) fn update_links(properties: &mut serde_json::Map<String, Value>, preview: Option<&Preview>) {
    let mut items = properties.get("links").and_then(props_json).and_then(|v| v.as_array().cloned()).unwrap_or_default();
    let old_count = items.len();
    items.retain(|item| item.get("previewenabled").is_none() && item.get("preview").is_none());
    if properties.remove("urlpreviews").is_none() && preview.is_none() && old_count == items.len() { return; }
    if let Some(link) = preview.and_then(Preview::link) { items.insert(0, link); }
    properties.insert("links".into(), Value::String(Value::Array(items).to_string()));
}

fn fixture(dir: &Path) -> Option<Value> {
    serde_json::from_slice(&std::fs::read(dir.join("previews.json")).ok()?).ok()
}

fn record(line: Value) {
    if let Some(path) = std::env::var_os("OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND") {
        write_synthetic_outbound(&path, &line);
    }
}

fn agent() -> ureq::Agent {
    ureq::Agent::new_with_config(ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(3))).max_redirects(0).build())
}

fn request(session: &Session, url: &str, headers: &Value) -> Option<ureq::Body> {
    if session.messaging_token.is_empty() { return None; }
    let mut req = agent().get(url).header("Authorization", format!("Bearer {}", session.messaging_token))
        .header("X-MS-Migration", "True").header("X-Ms-Test-User", "False");
    for (name, value) in headers.as_object()? {
        req = req.header(name.as_str(), value.as_str()?);
    }
    let response = req.call().ok()?;
    (response.status() == 200).then(|| response.into_body())
}

fn discovery(session: &Session, synthetic: Option<&Path>) -> Option<Value> {
    if let Some(dir) = synthetic {
        let data = fixture(dir)?;
        record(json!({"type":"media_discovery","method":"POST","url":"https://teams.microsoft.com/api/authsvc/v1.0/authz"}));
        return Some(data);
    }
    media_discovery_with(&agent(), &session.directory_token).ok()
}

fn endpoint(data: &Value) -> Option<String> {
    let base = data["regionGtms"]["urlpV2"].as_str()?.trim_end_matches('/');
    let url = web_url(base)?;
    (proxy(&url) && url.query().is_none() && url.fragment().is_none() && matches!(url.path(), "/" | "/urlp"))
        .then(|| base.to_owned())
}

fn lookup(session: &Session, target: &str, synthetic: Option<&Path>) -> Option<Card> {
    web_url(target)?;
    let data = discovery(session, synthetic)?;
    let base = endpoint(&data)?;
    const COMPONENT: &percent_encoding::AsciiSet = &percent_encoding::NON_ALPHANUMERIC
        .remove(b'-').remove(b'_').remove(b'.').remove(b'!').remove(b'~').remove(b'*').remove(b'\'').remove(b'(').remove(b')');
    let encoded = percent_encoding::utf8_percent_encode(target, COMPONENT);
    let url = format!("{base}/v1/url/richInfo?url={encoded}");
    let id = uuid()?;
    static SESSION_ID: OnceLock<String> = OnceLock::new();
    let headers = json!({"Content-Type":"application/x-www-form-urlencoded", "RequestId":id,"CorrelationId":id,
        "TransactionId":id, "x-ms-client-type":"desktop","x-ms-client-version":env!("CARGO_PKG_VERSION"),
        "x-ms-session-id": SESSION_ID.get_or_init(|| uuid().unwrap_or_default()),
        "x-ms-request-id":"","x-ms-client-caller":"","x-ms-object-id":""});
    let info = if synthetic.is_some() {
        record(json!({"type":"url_preview","method":"GET","url":url,"headers":headers}));
        let response = &data["responses"][target];
        if let Some(ms) = response["delay"].as_u64() { std::thread::sleep(Duration::from_millis(ms.min(5000))); }
        response.clone()
    } else {
        request(session, &url, &headers)?.with_config().limit(512 * 1024).read_json().ok()?
    };
    let mut preview = card(&info["urlInfo"], "thumbnail", None)?;
    preview.title.get_or_insert_default();
    preview.description.get_or_insert_default();
    preview.thumbnail.get_or_insert_default();
    Some(preview)
}

pub fn thumbnail(session: &Session, src: &str, synthetic: Option<&Path>) -> Option<Vec<u8>> {
    if !thumbnail_url(src) { return None; }
    let target = if let Some(path) = src.strip_prefix("https://urlp.asm.skype.com/") {
        let base = endpoint(&discovery(session, synthetic)?)?;
        format!("{base}/{path}")
    } else {
        src.to_owned()
    };
    let url = format!("{target}&v=1");
    let headers = json!({"Accept":"*/*","X-MS-Client-Version":env!("CARGO_PKG_VERSION")});
    if let Some(dir) = synthetic {
        let data = fixture(dir)?;
        record(json!({"type":"preview_image","method":"GET","url":url,"headers":headers}));
        if data["images"][&url] != true { return None; }
        return std::fs::read(dir.join("preview.png")).ok();
    }
    request(session, &url, &headers)?.with_config().limit(5 * 1024 * 1024).read_to_vec().ok()
}
