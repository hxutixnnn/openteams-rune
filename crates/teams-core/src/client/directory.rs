#[allow(unused_imports)]
use super::*;

pub(super) fn validated_directory_base(base: &str) -> Option<String> {
    let rest = base.strip_prefix("https://teams.cloud.microsoft/api/mt/")?;
    let region = rest.trim_end_matches('/');
    if region.is_empty()
        || !region
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-')
    {
        return None;
    }
    Some(format!("https://teams.cloud.microsoft/api/mt/{region}"))
}

pub fn directory_base(session: &Session) -> Option<String> {
    if let Some(base) = validated_directory_base(&session.directory_base) {
        return Some(base);
    }
    for source in [&session.csa_base, &session.messaging_base] {
        for prefix in [
            "https://teams.cloud.microsoft/api/csa/",
            "https://teams.cloud.microsoft/api/chatsvc/",
        ] {
            if let Some(rest) = source.strip_prefix(prefix) {
                let region: String = rest
                    .trim_end_matches('/')
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
                    .collect();
                if let Some(base) =
                    validated_directory_base(&format!("https://teams.cloud.microsoft/api/mt/{region}"))
                {
                    return Some(base);
                }
            }
        }
    }
    None
}

pub fn oid_of(person_id: &str) -> Option<String> {
    let raw = person_id
        .strip_prefix("8:orgid:")
        .unwrap_or(person_id)
        .trim()
        .to_lowercase();
    let bytes = raw.as_bytes();
    if bytes.len() != 36 {
        return None;
    }
    for (i, b) in bytes.iter().enumerate() {
        let ok = if matches!(i, 8 | 13 | 18 | 23) {
            *b == b'-'
        } else {
            b.is_ascii_hexdigit()
        };
        if !ok {
            return None;
        }
    }
    Some(raw)
}

pub(super) fn fetch_directory_image(session: &Session, url: &str) -> Result<Vec<u8>, String> {
    if session.directory_token.is_empty() {
        return Err("no directory token".to_string());
    }
    let agent = ureq::Agent::new_with_defaults();
    let mut resp = agent
        .get(url)
        .header("Authorization", format!("Bearer {}", session.directory_token))
        .header("Accept", "image/*")
        .call()
        .map_err(|e| match e {
            ureq::Error::StatusCode(code) => format!("photo HTTP {code}"),
            other => other.to_string(),
        })?;
    let status = resp.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(format!("photo HTTP {status}"));
    }
    resp.body_mut()
        .with_config()
        .limit(1_000_000)
        .read_to_vec()
        .map_err(|e| e.to_string())
}

pub fn fetch_profile_photo(session: &Session, oid: &str) -> Result<Vec<u8>, String> {
    let Some(oid) = oid_of(oid) else {
        return Err("not a person id".to_string());
    };
    let base = directory_base(session).ok_or("no directory address")?;
    let url = format!(
        "{base}/beta/users/{}/profilepicturev2/8:orgid:{oid}",
        esc(&session.account_id)
    );
    fetch_directory_image(session, &url)
}

pub fn merged_users_json(members: &[(String, String)]) -> String {
    let mut sorted: Vec<&(String, String)> = members.iter().collect();
    sorted.sort_by(|a, b| a.1.cmp(&b.1));
    let users: Vec<Value> = sorted
        .iter()
        .take(3)
        .map(|(oid, name)| {
            serde_json::json!({
                "userId": format!("8:orgid:{oid}"),
                "displayName": name.chars().take(200).collect::<String>(),
            })
        })
        .collect();
    Value::Array(users).to_string()
}

pub fn fetch_group_photo(session: &Session, users_json: &str) -> Result<Vec<u8>, String> {
    let base = directory_base(session).ok_or("no directory address")?;
    let url = format!(
        "{base}/beta/users/{}/mergedProfilePicturev2?usersInfo={}&size=48",
        esc(&session.account_id),
        esc(users_json)
    );
    fetch_directory_image(session, &url)
}
