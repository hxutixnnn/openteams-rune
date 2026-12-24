use std::io::Read;
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::{MediaAccess, media_access, media_discovery, write_synthetic_outbound};
use crate::domain::Session;

mod files;
pub use files::{FileUpload, MAX_CHAT_FILE_BYTES, upload_file};
pub(crate) use files::{file_cards, share_files};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Uploaded {
    Image { id: String, url: String, alt: String },
    File(Box<FileUpload>),
    Gif(super::gif::Gif),
}

pub(crate) fn append_uploads<'a>(html: &mut String, uploads: &'a [Uploaded]) -> Vec<&'a str> {
    let mut references = Vec::new();
    for upload in uploads {
        if let Uploaded::Gif(gif) = upload {
            gif.append(html);
        }
        if let Uploaded::Image { id, url, alt } = upload {
            references.push(id.as_str());
            let id = super::escape_html(id);
            let url = super::escape_html(url);
            let alt = super::escape_html(alt);
            let alt = if alt.is_empty() { String::new() } else { format!(r#" alt="{alt}""#) };
            html.push_str(&format!(
                r#"<p><img id="{id}" itemid="{id}" href="{url}" target-src="{url}" src="{url}"{alt} itemtype="http://schema.skype.com/AMSImage"></p>"#
            ));
        }
    }
    references
}

fn media_base(data: &Value, key: &str) -> Result<String, String> {
    let base = data["regionGtms"][key].as_str().unwrap_or_default().trim_end_matches('/');
    let host = base.strip_prefix("https://").unwrap_or_default();
    if !host.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-'))
        || media_access(base) != Ok(MediaAccess::Skype)
    {
        return Err("Missing Teams media address".into());
    }
    Ok(base.to_string())
}

fn record(request: Value) -> Result<(), String> {
    let path = std::env::var_os("OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND").ok_or("Missing outbound path")?;
    write_synthetic_outbound(&path, &request);
    Ok(())
}

fn upload_error(error: ureq::Error) -> String {
    match error {
        ureq::Error::StatusCode(status) => format!("Upload failed (HTTP {status})"),
        _ => "Upload failed".into(),
    }
}

fn upload_agent() -> ureq::Agent {
    ureq::Agent::new_with_config(
        ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(90))).max_redirects(0).build(),
    )
}

fn fixture(synthetic: Option<&Path>) -> Result<Option<Value>, String> {
    synthetic.map(|dir| {
        let data = std::fs::read(dir.join("upload.json")).map_err(|_| "Missing upload fixture")?;
        serde_json::from_slice(&data).map_err(|_| "Invalid upload fixture".to_string())
    }).transpose()
}

struct UploadReader<'a> {
    bytes: &'a [u8],
    sent: usize,
    progress: &'a mut dyn FnMut(u8) -> bool,
}

impl Read for UploadReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if !(self.progress)((self.sent * 95 / self.bytes.len()) as u8) {
            return Err(std::io::Error::other("Upload cancelled"));
        }
        let n = (&self.bytes[self.sent..]).read(buf)?;
        self.sent += n;
        Ok(n)
    }
}

pub fn upload_image(
    session: &Session,
    chat: &str,
    bytes: &[u8],
    synthetic: Option<&Path>,
    attempt: usize,
    mut progress: impl FnMut(u8) -> bool,
) -> Result<Uploaded, String> {
    if bytes.is_empty() || session.messaging_token.is_empty() {
        return Err("Missing image or Teams session".into());
    }
    let fixture = fixture(synthetic)?;
    let discovery = if let Some(data) = &fixture {
        record(json!({"type":"media_discovery","method":"POST","url":"https://teams.microsoft.com/api/authsvc/v1.0/authz"}))?;
        data.clone()
    } else {
        media_discovery(&session.directory_token).map_err(|_| "Could not connect to Teams media")?
    };
    let base = media_base(&discovery, "amsV2")?;
    let view = media_base(&discovery, "ams")?;
    let url = format!("{base}/v1/objects/");
    let body = json!({"type":"pish/image","permissions":{(chat):["read"]},"sharingMode":"Inline","filename":"MicrosoftTeams-image.png"});
    let agent = upload_agent();
    let request = |req: ureq::RequestBuilder<ureq::typestate::WithBody>| {
        req.header("Authorization", format!("Bearer {}", session.messaging_token))
            .header("X-MS-Migration", "True").header("X-Ms-Test-User", "False")
    };
    if !progress(0) {
        return Err("Upload cancelled".into());
    }
    let object = if let Some(data) = &fixture {
        record(json!({"type":"media_create","method":"POST","url":url,"sharingMode":"Inline","body":body}))?;
        data["objects"][attempt].clone()
    } else {
        request(agent.post(&url)).header("x-ams-post-sharing-mode", "Inline")
            .header("Content-Type", "application/json").header("Accept", "application/json")
            .send_json(body).map_err(upload_error)?.body_mut().read_json::<Value>()
            .map_err(|_| "Invalid Teams media response")?
    };
    let id = object["id"].as_str().filter(|id| !id.is_empty() && id.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_')))
        .ok_or("Missing Teams image ID")?;
    let url = format!("{base}/v1/objects/{id}/content/imgpsh");
    let mut reader = UploadReader { bytes, sent: 0, progress: &mut progress };
    let status = if let Some(data) = &fixture {
        std::thread::sleep(Duration::from_millis(data["delayMs"].as_u64().unwrap_or(0)));
        std::io::copy(&mut reader, &mut std::io::sink()).map_err(|e| e.to_string())?;
        record(json!({"type":"media_upload","method":"PUT","url":url,"contentType":"application/octet-stream",
            "bytes":bytes.len(),"sha256":format!("{:x}",Sha256::digest(bytes))}))?;
        object["status"].as_u64().unwrap_or_default()
    } else {
        let response = request(agent.put(&url)).header("Content-Type", "application/octet-stream")
            .header("Content-Length", bytes.len().to_string())
            .send(ureq::SendBody::from_reader(&mut reader)).map_err(upload_error)?;
        u64::from(response.status().as_u16())
    };
    if !(200..300).contains(&status) {
        return Err(format!("Upload failed (HTTP {status})"));
    }
    Ok(Uploaded::Image { id: id.into(), url: format!("{view}/v1/objects/{id}/views/imgo"), alt: String::new() })
}
