#[allow(unused_imports)]
use super::*;

pub fn shared_items(session: &Session, chat_id: &str) -> Result<Vec<SharedItem>, String> {
    if session.search_token.is_empty() {
        return Err("no search token".to_string());
    }
    let anchor = format!("OID:{}@{}", session.account_id, session.tenant_id);
    let url = format!(
        "https://substrate.office.com/AllFiles/api/users('{anchor}')/AllShared?ThreadId={}&ItemTypes=File&ItemTypes=Link&PageSize=50",
        esc(chat_id)
    );
    let agent = ureq::Agent::new_with_defaults();
    let mut resp = agent
        .get(&url)
        .header("Authorization", format!("Bearer {}", session.search_token))
        .header("Accept", "application/json")
        .header("X-AnchorMailbox", &anchor)
        .call()
        .map_err(|e| match e {
            ureq::Error::StatusCode(code) => format!("shared HTTP {code}"),
            other => other.to_string(),
        })?;
    let v: Value = resp
        .body_mut()
        .with_config()
        .limit(5_000_000)
        .read_json()
        .map_err(|e| e.to_string())?;
    let safe_url = |text: Option<&str>| -> String {
        match text {
            Some(t) if t.starts_with("https://") && t.len() <= 8192 => t.to_string(),
            _ => String::new(),
        }
    };
    let mut out = Vec::new();
    if let Some(items) = v.get("Items").and_then(|i| i.as_array()) {
        for item in items {
            let shared_by = s(item, "SharedByDisplayName").unwrap_or_default();
            let shared_date = s(item, "SharedDateTime").unwrap_or_default();
            if let Some(file) = item.get("FileData") {
                let title = s(file, "FileName").unwrap_or_default();
                if title.is_empty() {
                    continue;
                }
                let url = {
                    let u = safe_url(s(file, "WebUrl").as_deref());
                    if u.is_empty() { safe_url(s(file, "FileUrl").as_deref()) } else { u }
                };
                out.push(SharedItem {
                    kind: "file".to_string(),
                    title,
                    url,
                    shared_by,
                    shared_date,
                });
            } else if let Some(link) = item.get("WeblinkData") {
                let url = safe_url(s(link, "WebUrl").as_deref());
                if url.is_empty() {
                    continue;
                }
                let title = s(link, "Title")
                    .filter(|t| !t.is_empty())
                    .or_else(|| host_of(&url))
                    .unwrap_or_else(|| "Link".to_string());
                out.push(SharedItem {
                    kind: "link".to_string(),
                    title,
                    url,
                    shared_by,
                    shared_date,
                });
            }
        }
    }
    Ok(out)
}
