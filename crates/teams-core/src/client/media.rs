#[allow(unused_imports)]
use super::*;

#[derive(Clone)]
pub struct SkypeCred {
    pub token: String,
    pub expires: i64,
    pub hosts: Vec<String>,
}

pub(super) fn host_of(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://")?;
    let host = rest.split('/').next()?.split(':').next()?.split('?').next()?;
    if host.is_empty() || host.contains('@') {
        None
    } else {
        Some(host.to_string())
    }
}

pub(super) fn media_discovery(directory_token: &str) -> Result<Value, String> {
    media_discovery_with(&ureq::Agent::new_with_defaults(), directory_token)
}

pub(super) fn media_discovery_with(agent: &ureq::Agent, directory_token: &str) -> Result<Value, String> {
    if directory_token.is_empty() {
        return Err("no directory token".to_string());
    }
    let mut resp = agent
        .post("https://teams.microsoft.com/api/authsvc/v1.0/authz")
        .header("Authorization", format!("Bearer {directory_token}"))
        .send_empty()
        .map_err(|e| match e {
            ureq::Error::StatusCode(code) => format!("authsvc HTTP {code}"),
            other => other.to_string(),
        })?;
    resp.body_mut().read_json().map_err(|e| e.to_string())
}

pub fn skype_credential(directory_token: &str) -> Result<SkypeCred, String> {
    let v = media_discovery(directory_token)?;
    let token = s(&v, "skypeToken")
        .or_else(|| v.get("tokens").and_then(|t| s(t, "skypeToken")))
        .ok_or("authsvc response missing skype token")?;
    let expires_in = v
        .get("expiresIn")
        .and_then(|n| n.as_f64())
        .or_else(|| v.get("tokens").and_then(|t| t.get("expiresIn")).and_then(|n| n.as_f64()))
        .unwrap_or(3600.0);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let mut hosts = Vec::new();
    if let Some(gtms) = v.get("regionGtms") {
        for key in ["ams", "amsV2"] {
            if let Some(host) = gtms.get(key).and_then(|u| u.as_str()).and_then(host_of) {
                if host.ends_with(".asm.skype.com") && !hosts.contains(&host) {
                    hosts.push(host);
                }
            }
        }
    }
    if hosts.is_empty() {
        hosts.push("us-api.asm.skype.com".to_string());
    }
    Ok(SkypeCred {
        token,
        expires: now + expires_in as i64,
        hosts,
    })
}

pub fn fullsize_image_url(url: &str) -> String {
    let (path, suffix) = match url.find('?') {
        Some(i) => (&url[..i], &url[i..]),
        None => (url, ""),
    };
    match path.rfind("/views/") {
        Some(i) => {
            let view = if path.ends_with("_anim") {
                "imgpsh_fullsize_anim"
            } else {
                "imgpsh_fullsize"
            };
            format!("{}{}{}", &path[..i + 7], view, suffix)
        }
        None => url.to_string(),
    }
}

pub(super) fn media_is_plain_cdn(host: &str) -> bool {
    host.ends_with(".teams.cdn.office.net") || host.ends_with(".giphy.com")
}

/// How a media URL is fetched: with the signed-in person's Skype token (Teams' own image hosts,
/// including the regional AsyncGW ones), or as a plain public CDN read (Giphy, Teams' public
/// static host).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaAccess {
    Skype,
    Public,
}

/// What `url` needs before it can be read, from its host alone. A host outside the two families
/// is refused, so a lookalike (`asyncgw.teams.microsoft.com.evil.example`) never gets a token or
/// a read.
pub fn media_access(url: &str) -> Result<MediaAccess, String> {
    let target = fullsize_image_url(url);
    let host = host_of(&target).ok_or("unsafe media URL")?;
    if media_is_plain_cdn(&host) || crate::emoji::fluent_asset(&target) {
        return Ok(MediaAccess::Public);
    }
    if host.ends_with(".asm.skype.com") || host == "asyncgw.teams.microsoft.com" || host.ends_with(".asyncgw.teams.microsoft.com") {
        return Ok(MediaAccess::Skype);
    }
    Err("media host not allowed".to_string())
}

/// Fetches `url` through `get`, which takes the URL and the `Authorization` header to send (`None`
/// for a public read), so a proof can stand a mock transport in for the network. The host decides
/// the header: a public GIF is read with no credential and needs none, and a Teams image host
/// requires the Skype token.
pub fn fetch_image_with(url: &str, cred: Option<&SkypeCred>, get: impl Fn(&str, Option<&str>) -> Result<Vec<u8>, String>) -> Result<Vec<u8>, String> {
    let target = fullsize_image_url(url);
    match media_access(&target)? {
        MediaAccess::Public => get(&target, None),
        MediaAccess::Skype => {
            let cred = cred.ok_or("no media credential")?;
            get(&target, Some(&format!("skype_token {}", cred.token)))
        }
    }
}

pub fn fetch_image(url: &str, cred: Option<&SkypeCred>) -> Result<Vec<u8>, String> {
    fetch_image_with(url, cred, |target, authorization| {
        let agent = ureq::Agent::new_with_defaults();
        let mut req = agent.get(target).header("Accept", "image/*");
        if let Some(authorization) = authorization {
            req = req.header("Authorization", authorization);
        }
        let mut resp = req.call().map_err(|e| match e {
            ureq::Error::StatusCode(code) => format!("media HTTP {code}"),
            other => other.to_string(),
        })?;
        resp.body_mut()
            .with_config()
            .limit(8_000_000)
            .read_to_vec()
            .map_err(|e| e.to_string())
    })
}
