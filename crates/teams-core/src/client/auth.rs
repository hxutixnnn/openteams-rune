#[allow(unused_imports)]
use super::*;

pub(super) fn exchange_refresh(
    agent: &ureq::Agent,
    tenant: &str,
    refresh_token: &str,
    client_id: &str,
    scope: &str,
) -> Result<(String, Option<String>, Option<String>), String> {
    let url = format!("https://login.microsoftonline.com/{tenant}/oauth2/v2.0/token");
    let body = format!(
        "client_id={}&grant_type=refresh_token&refresh_token={}&scope={}",
        esc(client_id),
        esc(refresh_token),
        esc(scope)
    );
    let mut resp = agent
        .post(&url)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .header("Origin", "https://teams.cloud.microsoft")
        .send(body)
        .map_err(|e| match e {
            ureq::Error::StatusCode(code) => format!("refresh HTTP {code}"),
            other => other.to_string(),
        })?;
    let status = resp.status().as_u16();
    let v: Value = resp.body_mut().read_json().map_err(|e| e.to_string())?;
    if status != 200 {
        return Err(format!("refresh HTTP {status}"));
    }
    let access = s(&v, "access_token").ok_or("refresh response missing token")?;
    let new_refresh = s(&v, "refresh_token");
    let expiry = v
        .get("expires_in")
        .and_then(|x| x.as_f64())
        .map(|secs| {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            (now as f64 + secs).to_string()
        });
    Ok((access, new_refresh, expiry))
}

/// Renew the CSA and messaging access tokens from the stored refresh token.
/// Mirrors the original exchange: tenant token endpoint, form grant, scopes
/// for chatsvcagg and ic3. Returns the updated session to persist.
pub fn renew_session(session: &Session) -> Result<Session, String> {
    if session.tenant_id.is_empty() || session.refresh_token.is_empty() {
        return Err("no refresh token to renew with".to_string());
    }
    let agent = ureq::Agent::new_with_defaults();
    let mut out = session.clone();
    let client_id = if session.client_id.is_empty() {
        "5e3ce6c0-2b1f-4285-8d4b-75ee78787346"
    } else {
        session.client_id.as_str()
    };
    let (csa, rt, expiry) =
        exchange_refresh(&agent, &session.tenant_id, &session.refresh_token, client_id, "https://chatsvcagg.teams.microsoft.com/.default")?;
    out.csa_token = csa;
    if expiry.is_some() {
        out.csa_expiry = expiry;
    }
    if let Some(rt) = rt {
        out.refresh_token = rt;
    }
    if !session.messaging_token.is_empty() {
        if let Ok((token, rt2, _)) = exchange_refresh(
            &agent,
            &session.tenant_id,
            &out.refresh_token,
            client_id,
            "https://ic3.teams.office.com/.default",
        ) {
            out.messaging_token = token;
            if let Some(rt2) = rt2 {
                out.refresh_token = rt2;
            }
        }
    }
    if let Ok((token, rt3, exp3)) = exchange_refresh(
        &agent,
        &session.tenant_id,
        &out.refresh_token,
        client_id,
        "https://outlook.office.com/.default",
    ) {
        out.search_token = token;
        if exp3.is_some() {
            out.search_expiry = exp3;
        }
        if let Some(rt3) = rt3 {
            out.refresh_token = rt3;
        }
    }
    if let Ok((token, rt4, exp4)) = exchange_refresh(
        &agent,
        &session.tenant_id,
        &out.refresh_token,
        client_id,
        "https://api.spaces.skype.com/.default",
    ) {
        out.directory_token = token;
        if exp4.is_some() {
            out.directory_expiry = exp4;
        }
        if let Some(rt4) = rt4 {
            out.refresh_token = rt4;
        }
    }
    if let Ok((token, rt5, exp5)) = exchange_refresh(
        &agent,
        &session.tenant_id,
        &out.refresh_token,
        client_id,
        "https://graph.microsoft.com/.default",
    ) {
        out.graph_token = token;
        if exp5.is_some() {
            out.graph_expiry = exp5;
        }
        if let Some(rt5) = rt5 {
            out.refresh_token = rt5;
        }
    }
    Ok(out)
}

pub fn now_epoch_secs() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

pub fn token_expiring_within(expiry: &Option<String>, within_secs: f64, now_secs: f64) -> bool {
    match expiry {
        None => true,
        Some(s) => s.parse::<f64>().map(|exp| exp <= now_secs + within_secs).unwrap_or(true),
    }
}

pub fn token_stale(expiry: &Option<String>) -> bool {
    token_expiring_within(expiry, 60.0, now_epoch_secs())
}

pub fn proactive_renew_due(session: &Session, now_secs: f64) -> bool {
    !session.refresh_token.is_empty() && token_expiring_within(&session.csa_expiry, 600.0, now_secs)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuthTier {
    Live,
    ProactiveRenew,
    SilentWebAuth,
    VisibleSignIn,
}

pub fn auth_tier(session: Option<&Session>, now_secs: f64) -> AuthTier {
    let Some(session) = session.filter(|s| s.is_signed_in()) else {
        return AuthTier::SilentWebAuth;
    };
    if proactive_renew_due(session, now_secs) {
        AuthTier::ProactiveRenew
    } else if token_expiring_within(&session.csa_expiry, 600.0, now_secs) {
        AuthTier::SilentWebAuth
    } else {
        AuthTier::Live
    }
}
