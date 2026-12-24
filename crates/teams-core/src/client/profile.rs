use std::path::Path;

use serde_json::json;
use sha2::{Digest, Sha256};

use super::write_synthetic_outbound;
use crate::domain::Session;

pub const MAX_PHOTO_BYTES: usize = 4 * 1024 * 1024;
pub const PHOTO_URL: &str = "https://graph.microsoft.com/v1.0/me/photo/$value";

pub fn photo_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        Some("image/jpeg")
    } else {
        None
    }
}

pub fn update_photo(session: &Session, bytes: &[u8], synthetic: Option<&Path>) -> Result<(), String> {
    if bytes.is_empty() || bytes.len() > MAX_PHOTO_BYTES {
        return Err("Choose an image up to 4 MB.".to_string());
    }
    let mime = photo_mime(bytes).ok_or("Choose a PNG or JPEG image.")?;
    if session.graph_token.is_empty() {
        return Err("no graph token".to_string());
    }
    if let Some(dir) = synthetic {
        let outbound = std::env::var_os("OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND");
        if let Some(path) = outbound {
            let record = json!({
                "type": "profile_photo",
                "method": "PUT",
                "url": PHOTO_URL,
                "contentType": mime,
                "bytes": bytes.len(),
                "sha256": format!("{:x}", Sha256::digest(bytes)),
                "authorization": format!("Bearer {}", session.graph_token),
            });
            write_synthetic_outbound(&path, &record);
        }
        if let Ok(body) = std::fs::read(dir.join("profile-photo.json")) {
            let response: serde_json::Value = serde_json::from_slice(&body).map_err(|_| "Invalid profile photo fixture".to_string())?;
            let status = response["status"].as_u64().unwrap_or(200);
            if !(200..300).contains(&status) {
                return Err(format!("Profile photo failed (HTTP {status})"));
            }
        }
        return Ok(());
    }
    let agent = ureq::Agent::new_with_config(ureq::Agent::config_builder().timeout_global(Some(std::time::Duration::from_secs(30))).build());
    let response = agent
        .put(PHOTO_URL)
        .header("Authorization", format!("Bearer {}", session.graph_token))
        .header("Content-Type", mime)
        .send(bytes)
        .map_err(|error| match error {
            ureq::Error::StatusCode(code) => format!("Profile photo failed (HTTP {code})"),
            other => other.to_string(),
        })?;
    let status = response.status().as_u16();
    if (200..300).contains(&status) {
        Ok(())
    } else {
        Err(format!("Profile photo failed (HTTP {status})"))
    }
}
