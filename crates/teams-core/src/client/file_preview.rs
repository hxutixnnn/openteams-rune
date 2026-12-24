use std::path::Path;

use base64::Engine as _;
use serde_json::json;

use super::write_synthetic_outbound;
use crate::domain::Session;

pub const MAX_PREVIEW_BYTES: usize = 5 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewKind {
    Text,
    Image,
    Unsupported,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PreviewBody {
    Text(String),
    Image(Vec<u8>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct FilePreview {
    pub name: String,
    pub mime: String,
    pub body: PreviewBody,
}

fn extension(name: &str) -> String {
    name.rsplit_once('.').map(|(_, ext)| ext.to_ascii_lowercase()).unwrap_or_default()
}

pub fn kind_for(name: &str) -> PreviewKind {
    match extension(name).as_str() {
        "txt" | "md" | "csv" | "log" | "json" | "xml" | "yaml" | "yml" => PreviewKind::Text,
        "png" | "jpg" | "jpeg" | "gif" | "webp" => PreviewKind::Image,
        _ => PreviewKind::Unsupported,
    }
}

pub fn is_previewable(name: &str) -> bool {
    kind_for(name) != PreviewKind::Unsupported
}

fn mime_for(kind: PreviewKind, name: &str) -> String {
    match kind {
        PreviewKind::Text => "text/plain".to_string(),
        PreviewKind::Image => match extension(name).as_str() {
            "jpg" | "jpeg" => "image/jpeg".to_string(),
            "gif" => "image/gif".to_string(),
            "webp" => "image/webp".to_string(),
            _ => "image/png".to_string(),
        },
        PreviewKind::Unsupported => "application/octet-stream".to_string(),
    }
}

fn image_ok(bytes: &[u8]) -> bool {
    bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        || bytes.starts_with(b"\xff\xd8\xff")
        || bytes.starts_with(b"GIF87a")
        || bytes.starts_with(b"GIF89a")
        || (bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP")
}

fn safe_url(url: &str) -> bool {
    url.starts_with("https://") && !url.chars().any(|c| c.is_control() || c.is_whitespace())
}

fn build(name: &str, kind: PreviewKind, bytes: Vec<u8>) -> Result<FilePreview, String> {
    if bytes.len() > MAX_PREVIEW_BYTES {
        return Err("File is too large to preview.".to_string());
    }
    let mime = mime_for(kind, name);
    let body = match kind {
        PreviewKind::Text => PreviewBody::Text(String::from_utf8(bytes).map_err(|_| "File is not valid UTF-8 text.".to_string())?),
        PreviewKind::Image => {
            if !image_ok(&bytes) {
                return Err("File is not a recognized image.".to_string());
            }
            PreviewBody::Image(bytes)
        }
        PreviewKind::Unsupported => return Err("This file type opens outside the app.".to_string()),
    };
    Ok(FilePreview { name: name.to_string(), mime, body })
}

fn synthetic_preview(dir: &Path, session: &Session, url: &str) -> Result<(u64, Vec<u8>), String> {
    let body = std::fs::read(dir.join("preview.json")).map_err(|_| "Missing preview fixture".to_string())?;
    let data: serde_json::Value = serde_json::from_slice(&body).map_err(|_| "Invalid preview fixture".to_string())?;
    let entry = &data["files"][url];
    if !entry.is_object() {
        return Err("Preview file not found.".to_string());
    }
    let outbound = std::env::var_os("OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND");
    if let Some(path) = outbound {
        let record = json!({
            "type": "file_preview",
            "method": "GET",
            "url": url,
            "authorization": format!("Bearer {}", session.graph_token),
        });
        write_synthetic_outbound(&path, &record);
    }
    let status = entry["status"].as_u64().unwrap_or(200);
    let encoded = entry["base64"].as_str().unwrap_or_default();
    let bytes = base64::engine::general_purpose::STANDARD.decode(encoded).map_err(|_| "Invalid preview fixture data".to_string())?;
    Ok((status, bytes))
}

pub fn fetch_preview(session: &Session, name: &str, url: &str, synthetic: Option<&Path>) -> Result<FilePreview, String> {
    let kind = kind_for(name);
    if kind == PreviewKind::Unsupported {
        return Err("This file type opens outside the app.".to_string());
    }
    if !safe_url(url) {
        return Err("Cannot preview an unsafe file address.".to_string());
    }
    if session.graph_token.is_empty() {
        return Err("no graph token".to_string());
    }
    let (status, bytes) = if let Some(dir) = synthetic {
        synthetic_preview(dir, session, url)?
    } else {
        let agent = ureq::Agent::new_with_config(ureq::Agent::config_builder().timeout_global(Some(std::time::Duration::from_secs(30))).build());
        let mut response = agent
            .get(url)
            .header("Authorization", format!("Bearer {}", session.graph_token))
            .header("Accept", "*/*")
            .call()
            .map_err(|error| match error {
                ureq::Error::StatusCode(code) => format!("Preview failed (HTTP {code})"),
                other => other.to_string(),
            })?;
        let status = u64::from(response.status().as_u16());
        let bytes = response.body_mut().with_config().limit(MAX_PREVIEW_BYTES as u64 + 1).read_to_vec().map_err(|_| "Could not read preview.".to_string())?;
        (status, bytes)
    };
    if !(200..300).contains(&status) {
        return Err(format!("Preview failed (HTTP {status})"));
    }
    build(name, kind, bytes)
}
