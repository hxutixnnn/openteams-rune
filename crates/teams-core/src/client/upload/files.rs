use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::{UploadReader, Uploaded, fixture, record, upload_agent, upload_error};
use crate::client::{HttpTeamsRead, TeamsRead, directory_base, esc, exchange_refresh, oid_of};
use crate::domain::{Chat, Session};

pub const MAX_CHAT_FILE_BYTES: usize = 10 << 20;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FileUpload {
    id: String,
    item: String,
    name: String,
    site: String,
    url: String,
    ids: Value,
    recipients: Vec<String>,
    link: Option<ShareLink>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct ShareLink {
    id: String,
    url: String,
}

fn recipients(session: &Session, chat: &Chat) -> Result<Vec<String>, String> {
    if !chat.thread_type.eq_ignore_ascii_case("chat") {
        return Err("Files require a work chat".into());
    }
    let mut ids = Vec::new();
    for person in &chat.members {
        let id = person.id.strip_prefix("8:orgid:").unwrap_or(&person.id);
        if !id.eq_ignore_ascii_case(&session.account_id) {
            ids.push(oid_of(id).ok_or("Unsupported chat member")?);
        }
    }
    ids.sort();
    ids.dedup();
    if ids.is_empty() || ids.len() > 100 {
        return Err("Cannot verify recipients".into());
    }
    Ok(ids)
}

fn origin(site: &str) -> Result<&str, String> {
    let (origin, owner) = site.split_once("/personal/").ok_or("Invalid OneDrive site")?;
    let host = origin.strip_prefix("https://").and_then(|s| s.strip_suffix(".sharepoint.com"));
    if !host.is_some_and(|h| !h.is_empty() && h.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
        || owner.is_empty() || !owner.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    {
        return Err("Invalid OneDrive site".into());
    }
    Ok(origin)
}

fn authorize(session: &Session, site: &str, synthetic: bool) -> Result<String, String> {
    let scope = format!("{}/.default", origin(site)?);
    if synthetic {
        record(json!({"type":"sharepoint_scope","scope":scope}))?;
        return Ok(String::new());
    }
    if session.refresh_token.is_empty() || session.client_id.is_empty() {
        return Err("Sign in again to use OneDrive".into());
    }
    exchange_refresh(&upload_agent(), &session.tenant_id, &session.refresh_token, &session.client_id, &scope)
        .map(|(token, _, _)| format!("Bearer {token}"))
        .map_err(|_| "OneDrive sign-in required".into())
}

fn response(mut response: ureq::http::Response<ureq::Body>) -> Result<Value, String> {
    if !response.status().is_success() {
        return Err(format!("Upload failed (HTTP {})", response.status().as_u16()));
    }
    response.body_mut().with_config().limit(2_000_000).read_json().map_err(|_| "Invalid file response".into())
}

fn field<'a>(data: &'a Value, key: &str) -> Result<&'a str, String> {
    data[key].as_str().filter(|v| !v.is_empty()).ok_or_else(|| format!("Missing {key}"))
}

pub fn upload_file(
    session: &Session,
    chat: &Chat,
    name: &str,
    bytes: &[u8],
    synthetic: Option<&Path>,
    attempt: usize,
    mut progress: impl FnMut(u8) -> bool,
) -> Result<Uploaded, String> {
    if bytes.is_empty() || bytes.len() > MAX_CHAT_FILE_BYTES || name.is_empty()
        || name.contains(['/', '\\']) || matches!(name, "." | "..") || name.chars().any(char::is_control)
    {
        return Err("Invalid file or size".into());
    }
    let recipients = recipients(session, chat)?;
    let fixture = fixture(synthetic)?;
    let base = directory_base(session).ok_or("No Teams directory")?;
    let url = format!("{base}/beta/me/files/availability");
    let agent = upload_agent();
    let availability = if let Some(data) = &fixture {
        record(json!({"type":"file_availability","url":url,"method":"POST"}))?;
        data["availability"].clone()
    } else {
        response(agent.post(&url).header("Authorization", format!("Bearer {}", session.directory_token))
            .header("Content-Type", "application/json").header("x-ms-client-caller", "getPersonalSiteInfoForUpload")
            .header("X-MS-Migration", "True").header("X-Ms-Test-User", "False")
            .send_empty().map_err(upload_error)?)?
    };
    let site = field(&availability, "personalSiteUrl")?.trim_end_matches('/');
    let root = field(&availability, "personalRootFolderUrl")?;
    if !root.starts_with(&format!("{site}/")) {
        return Err("Invalid OneDrive folder".into());
    }
    let authorization = authorize(session, site, fixture.is_some())?;
    let url = format!("{site}/_api/v2.0/drive/root:/Microsoft%20Teams%20Chat%20Files/{}:/content?@name.conflictBehavior=rename&$select=*,sharepointIds,webDavUrl", esc(name));
    let prefer = "manualRedirect,pacToken=N";
    let mut reader = UploadReader { bytes, sent: 0, progress: &mut progress };
    let item = if let Some(data) = &fixture {
        std::thread::sleep(Duration::from_millis(data["delayMs"].as_u64().unwrap_or_default()));
        std::io::copy(&mut reader, &mut std::io::sink()).map_err(|e| e.to_string())?;
        record(json!({"type":"file_upload","url":url,"method":"PUT","contentType":"application/octet-stream",
            "prefer":prefer,"scenario":"ShareUploadFile","scenarioType":"AUO","bytes":bytes.len(),
            "sha256":format!("{:x}",Sha256::digest(bytes))}))?;
        let item = &data["files"][attempt];
        if let Some(code) = item["error"].as_u64() {
            return Err(format!("Upload failed (HTTP {code})"));
        }
        item.clone()
    } else {
        response(agent.put(&url).header("Authorization", authorization)
            .header("Scenario", "ShareUploadFile").header("ScenarioType", "AUO").header("Prefer", prefer)
            .header("Content-Type", "application/octet-stream").header("Content-Length", bytes.len().to_string())
            .send(ureq::SendBody::from_reader(&mut reader)).map_err(upload_error)?)?
    };
    let url = field(&item, "webDavUrl")?;
    let ids = &item["sharepointIds"];
    let id = oid_of(field(ids, "listItemUniqueId")?).ok_or("Invalid file identifier")?;
    if !url.starts_with(&format!("{site}/")) {
        return Err("Invalid uploaded file URL".into());
    }
    Ok(Uploaded::File(Box::new(FileUpload {
        id, item: field(&item, "id")?.into(), name: field(&item, "name")?.into(),
        site: site.into(), url: url.into(), recipients, link: None,
        ids: json!({"listId":ids["listId"],"listItemUniqueId":ids["listItemUniqueId"],"siteId":ids["siteId"],
            "webId":ids["webId"],"siteUrl":site,"driveId":item["parentReference"]["driveId"]}),
    })))
}

fn invite(session: &Session, file: &FileUpload, fixture: Option<&Value>) -> Result<ShareLink, String> {
    let authorization = authorize(session, &file.site, fixture.is_some())?;
    let id = oid_of(&file.id).ok_or("Invalid file identifier")?;
    let url = format!("{}/_api/v2.0/sites/root/items/{id}/driveItem/invite", file.site);
    let prefer = if file.recipients.len() >= 10 {
        "ReturnSpecificErrorCode,DeferRedeem,getDefaultLink"
    } else {
        "ReturnSpecificErrorCode,getDefaultLink"
    };
    let body = json!({"recipients":file.recipients.iter().map(|id| json!({"objectId":id})).collect::<Vec<_>>()});
    let reply = if let Some(data) = fixture {
        record(json!({"type":"file_invite","method":"POST","url":url,"body":body,"prefer":prefer,"scenario":"TeamsFiles"}))?;
        data["invite"].clone()
    } else {
        response(upload_agent().post(&url).header("Authorization", authorization)
            .header("Scenario", "TeamsFiles").header("Prefer", prefer).header("Content-Type", "application/json")
            .send_json(body).map_err(upload_error)?)?
    };
    let items = reply["value"].as_array().ok_or("Invalid sharing response")?;
    if items.iter().any(|entry| !entry["error"].is_null()
        || entry["failedRecipientResults"].as_array().is_some_and(|errors| !errors.is_empty()))
    {
        return Err("OneDrive could not share with all recipients".into());
    }
    let entry = items.iter().find(|item| item["link"]["webUrl"].is_string()).ok_or("Missing file sharing link")?;
    let link = field(&entry["link"], "webUrl")?;
    if !link.starts_with(&format!("{}/", origin(&file.site)?)) || link.contains(['\\', '\r', '\n']) {
        return Err("Invalid file sharing link".into());
    }
    Ok(ShareLink { id: field(entry, "id")?.into(), url: link.into() })
}

pub(crate) fn share_files(session: &Session, chat_id: &str, uploads: &mut [Uploaded], synthetic: Option<&Path>) -> Result<(), String> {
    let fixture = fixture(synthetic)?;
    let chats = if let Some(dir) = synthetic {
        let url = format!("{}/api/v2/teams/users/me/chats?pageSize=50", session.csa_base);
        record(json!({"type":"verify_recipients","method":"GET","url":url}))?;
        let data = std::fs::read(dir.join("chats.json")).map_err(|_| "Missing chat fixture")?;
        serde_json::from_slice::<Vec<Chat>>(&data).map_err(|_| "Invalid chat fixture")?
    } else {
        HttpTeamsRead::new(session.clone()).chats(None)?.0
    };
    let chat = chats.iter().find(|chat| chat.id == chat_id).ok_or("Cannot verify recipients")?;
    let current = recipients(session, chat)?;
    if uploads.iter().any(|upload| matches!(upload, Uploaded::File(file) if current != file.recipients)) {
        return Err("Chat membership changed".into());
    }
    for upload in uploads {
        if let Uploaded::File(file) = upload && file.link.is_none() {
            file.link = Some(invite(session, file, fixture.as_ref())?);
        }
    }
    Ok(())
}

pub(crate) fn file_cards(uploads: &[Uploaded]) -> Value {
    Value::Array(uploads.iter().filter_map(|upload| {
        let Uploaded::File(file) = upload else { return None };
        let ext = file.name.rsplit_once('.').map(|(_, ext)| ext.to_lowercase()).unwrap_or_default();
        let mut info = json!({"itemId":file.item,"fileUrl":file.url,"siteUrl":file.site,"serverRelativeUrl":""});
        if let Some(link) = &file.link {
            info["shareUrl"] = json!(link.url);
            info["shareId"] = json!(link.id);
        }
        Some(json!({
            "itemid":file.id,"fileName":file.name,"fileType":ext,"fileInfo":info,
            "fileChicletState":{"serviceName":"p2p","state":"active"},"@type":"http://schema.skype.com/File",
            "version":2,"id":file.id,"baseUrl":file.site,"objectUrl":file.url,"type":ext,"title":file.name,
            "state":"active","isUploadError":false,"botFileProperties":{},"filePreview":{},"sharepointIds":file.ids
        }))
    }).collect())
}
