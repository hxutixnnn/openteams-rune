#[allow(unused_imports)]
use super::*;

pub fn teams_channels(session: &Session) -> Result<Vec<TeamSection>, String> {
    if session.graph_token.is_empty() {
        return Err("no graph token".to_string());
    }
    let agent = ureq::Agent::new_with_defaults();
    let get = |url: &str| -> Result<Value, String> {
        let mut resp = agent
            .get(url)
            .header("Authorization", format!("Bearer {}", session.graph_token))
            .header("Accept", "application/json")
            .call()
            .map_err(|e| match e {
                ureq::Error::StatusCode(code) => format!("teams HTTP {code}"),
                other => other.to_string(),
            })?;
        resp.body_mut()
            .with_config()
            .limit(2_000_000)
            .read_json()
            .map_err(|e| e.to_string())
    };
    let mut teams: Vec<(String, String)> = Vec::new();
    let mut next: Option<String> = Some("https://graph.microsoft.com/beta/me/joinedTeams".to_string());
    for _ in 0..5 {
        let Some(url) = next.take() else { break };
        let page = get(&url)?;
        if let Some(items) = page.get("value").and_then(|v| v.as_array()) {
            for t in items {
                if let (Some(id), Some(name)) = (s(t, "id"), s(t, "displayName")) {
                    teams.push((id, name));
                }
            }
        }
        next = s(&page, "@odata.nextLink");
    }
    let mut out = Vec::new();
    for (team_id, team_name) in teams {
        let page = get(&format!(
            "https://graph.microsoft.com/beta/teams/{}/channels",
            esc(&team_id)
        ))?;
        let mut channels = Vec::new();
        if let Some(items) = page.get("value").and_then(|v| v.as_array()) {
            for c in items {
                if let (Some(id), Some(name)) = (s(c, "id"), s(c, "displayName")) {
                    channels.push(ChannelRef { id, name });
                }
            }
        }
        out.push(TeamSection {
            name: team_name,
            channels,
        });
    }
    Ok(out)
}
