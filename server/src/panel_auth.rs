//! Production panel authentication (post-migration batch 3,
//! BATCH6-DESIGN.md). Panel admins live in PG `panel_admins` with bcrypt
//! hashes; login verifies against them — there is no in-code fallback.
//! The authorization middleware guards the whole API except a small
//! allowlist; machine access keeps using the static ADMIN_TOKEN.

use axum::{
    extract::{Request, State},
    http::{HeaderMap, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    Json,
};
use tokio_postgres::Client;

use crate::state::AppState;
use crate::types::ErrorResponse;

pub async fn ensure_table(client: &Client) -> Result<(), String> {
    client
        .execute(
            "CREATE TABLE IF NOT EXISTS panel_admins (
                id serial PRIMARY KEY,
                username text UNIQUE NOT NULL,
                password_hash text NOT NULL,
                role text NOT NULL DEFAULT 'Super Admin',
                created_at timestamptz NOT NULL DEFAULT now(),
                last_login_at timestamptz
            )",
            &[],
        )
        .await
        .map_err(|e| {
            eprintln!("panel_auth: ensure_table failed: {e}");
            "database error".to_string()
        })?;
    Ok(())
}

/// F2: a fixed bcrypt hash used to equalise the cost of a login when the
/// account does not exist. It is a real bcrypt hash of an unguessable value,
/// not a credential; verifying against it keeps unknown-account logins on the
/// same code path (and cost) as known ones.
pub const DUMMY_BCRYPT_HASH: &str =
    "$2b$10$RL1GCN3Z3qSC.N8ecGf0OuXzLce4XuFZm6ETFeVG3Cy5TrvQI/wEu";

/// Verify panel credentials; on success returns the admin's role and
/// stamps last_login_at.
pub async fn verify_login(client: &Client, username: &str, password: &str) -> Option<String> {
    ensure_table(client).await.ok()?;
    let row = client
        .query_opt(
            "SELECT password_hash, role FROM panel_admins WHERE username = $1",
            &[&username],
        )
        .await
        .ok()?;
    // Always run exactly one bcrypt verify, even when the username is absent.
    let (hash, role) = match row {
        Some(r) => (r.get::<_, String>(0), Some(r.get::<_, String>(1))),
        None => (DUMMY_BCRYPT_HASH.to_string(), None),
    };
    let ok = bcrypt::verify(password, &hash).unwrap_or(false);
    match (ok, role) {
        (true, Some(role)) => {
            let _ = client
                .execute(
                    "UPDATE panel_admins SET last_login_at = now() WHERE username = $1",
                    &[&username],
                )
                .await;
            Some(role)
        }
        _ => None,
    }
}

pub async fn create_admin(
    client: &Client,
    username: &str,
    password: &str,
    role: &str,
) -> Result<(), String> {
    ensure_table(client).await?;
    let hash = bcrypt::hash(password, 10).map_err(|e| {
        eprintln!("panel_auth: bcrypt hash failed: {e}");
        "could not create admin".to_string()
    })?;
    client
        .execute(
            "INSERT INTO panel_admins (username, password_hash, role) VALUES ($1, $2, $3)",
            &[&username, &hash, &role],
        )
        .await
        .map_err(|e| {
            eprintln!("panel_auth: could not create admin: {e}");
            "could not create admin".to_string()
        })?;
    Ok(())
}

pub async fn change_password(
    client: &Client,
    username: &str,
    current: &str,
    new_password: &str,
) -> Result<(), String> {
    if verify_login(client, username, current).await.is_none() {
        return Err("current password is incorrect".to_string());
    }
    let hash = bcrypt::hash(new_password, 10).map_err(|e| {
        eprintln!("panel_auth: bcrypt hash failed: {e}");
        "password update failed".to_string()
    })?;
    client
        .execute(
            "UPDATE panel_admins SET password_hash = $2 WHERE username = $1",
            &[&username, &hash],
        )
        .await
        .map_err(|e| {
            eprintln!("panel_auth: password update failed: {e}");
            "password update failed".to_string()
        })?;
    Ok(())
}

fn is_public(path: &str) -> bool {
    path == "/api/v1/health"
        || path == "/api/v1/auth/login"
        || path == "/api/v1/auth/sso-exchange"
        || path == "/api/v1/auth/sso-domain-exchange"
        || path == "/api/v1/domain/login"
        || path.starts_with("/jmap")
        // Import endpoints authenticate in-handler: admin Bearer/session, or
        // HTTP Basic mailbox credentials scoped to the target mailbox (the
        // webmail Import view sends Basic, which this guard used to 401).
        || path.starts_with("/api/v1/import/")
        // Quarantine endpoints authenticate with HTTP Basic (mailbox email:password)
        // via IMAP, same model as /jmap, so they sit outside the Bearer-token guard.
        || (path.starts_with("/api/v1/client/mailboxes/")
            && path.contains("/quarantine"))
        // Spam prefs authenticate in-handler: admin session, or the mailbox
        // owner's own Basic/SSO credentials scoped to that mailbox.
        || (path.starts_with("/api/v1/client/mailboxes/") && path.ends_with("/spam-prefs"))
        // Mailbox self-service (app passwords, AI/MCP tokens, forwarding)
        // authenticates in-handler the same way: admin session, or the
        // mailbox owner's own Basic/SSO credentials for that mailbox.
        || (path.starts_with("/api/v1/client/mailboxes/")
            && (path.ends_with("/forwarding")
                || path.contains("/app-passwords")
                || path.contains("/mcp/")))
}

/// Authorization guard for the panel API. Passes with the static
/// ADMIN_TOKEN (machine/driver access) or a live admin session token
/// issued by admin_login. Everything else gets a 401.
pub async fn auth_guard(
    State(state): State<AppState>,
    req: Request,
    next: Next,
) -> Response {
    if is_public(req.uri().path()) {
        return next.run(req).await;
    }
    let token = req
        .headers()
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or("");
    let sec_header = req
        .headers()
        .get("x-affinmail-security-token")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    // WHM cpsess-style: a live session must also present its bound
    // security token. Static ADMIN_TOKEN / API keys are machine access.
    let mut ok = !token.is_empty()
        && (token == state.admin_token
            || state
                .admin_sessions
                .read()
                .unwrap()
                .get(token)
                .map(|s| {
                    s.expires_at > chrono::Utc::now().timestamp()
                        && (s.security_token.is_empty() || s.security_token == sec_header)
                })
                .unwrap_or(false));
    // Batch 4: domain sessions and domain API keys pass ONLY on the
    // domain panel surface; handlers re-check the domain scope.
    if !ok && req.uri().path().starts_with("/api/v1/domain/") {
        // I-2: domain sessions expire like admin sessions.
        if state
            .domain_sessions
            .read()
            .unwrap()
            .get(token)
            .map(|s| {
                s.expires_at > chrono::Utc::now().timestamp()
                    && (s.security_token.is_empty() || s.security_token == sec_header)
            })
            .unwrap_or(false)
        {
            ok = true;
        } else if token.starts_with("affkey_") {
            if let Ok(client) = crate::provision_db::connect_db().await {
                ok = crate::domain_panel::verify_api_key(&client, token).await.is_some();
            }
        }
    }
    if ok {
        next.run(req).await
    } else {
        (
            StatusCode::UNAUTHORIZED,
            Json(ErrorResponse::new(401, "Authentication required")),
        )
            .into_response()
    }
}

/// True when the request carries machine/admin credentials the guard
/// accepts (static ADMIN_TOKEN or a live admin session + its bound
/// security token). For handlers that sit outside the guard because they
/// also accept mailbox Basic auth (import).
pub fn is_admin_request(state: &AppState, headers: &HeaderMap) -> bool {
    let token = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or("");
    if token.is_empty() {
        return false;
    }
    if token == state.admin_token {
        return true;
    }
    let sec_header = headers
        .get("x-affinmail-security-token")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    state
        .admin_sessions
        .read()
        .unwrap()
        .get(token)
        .map(|s| {
            s.expires_at > chrono::Utc::now().timestamp()
                && (s.security_token.is_empty() || s.security_token == sec_header)
        })
        .unwrap_or(false)
}

/// Username owning a session token (for change-password).
pub fn session_username(state: &AppState, headers: &HeaderMap) -> Option<String> {
    let token = headers
        .get(axum::http::header::AUTHORIZATION)?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")?;
    state
        .admin_sessions
        .read()
        .unwrap()
        .get(token)
        .map(|s| s.username.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn import_paths_authenticate_in_handler() {
        // Webmail import sends mailbox Basic auth; the guard must let it
        // reach the handler, which scopes it to the target mailbox.
        assert!(is_public("/api/v1/import/eml"));
        assert!(is_public("/api/v1/import/mbox"));
        assert!(is_public("/api/v1/import/jobs"));
        assert!(!is_public("/api/v1/mailboxes"));
        assert!(!is_public("/api/v1/import"));
    }

    /// F2: an unknown username must still pay the bcrypt cost, so a known and
    /// an unknown account take comparable time. The dummy hash must itself be
    /// a valid bcrypt hash (verify must not error before doing the work).
    #[test]
    fn unknown_account_runs_bcrypt_like_known_account() {
        assert!(bcrypt::verify("anything", DUMMY_BCRYPT_HASH).unwrap_or(false) == false);

        let real = bcrypt::hash("correct-horse-battery", 10).unwrap();
        let t_known = Instant::now();
        let _ = bcrypt::verify("wrong-password", &real).unwrap_or(false);
        let known = t_known.elapsed();
        let t_unknown = Instant::now();
        let _ = bcrypt::verify("wrong-password", DUMMY_BCRYPT_HASH).unwrap_or(false);
        let unknown = t_unknown.elapsed();

        // Both must be well above the near-instant DB lookup (~sub-ms) and
        // within a generous factor of each other.
        let floor = Duration::from_millis(5);
        assert!(known > floor, "known verify too fast: {known:?}");
        assert!(unknown > floor, "unknown verify too fast: {unknown:?}");
        let ratio = known.as_secs_f64() / unknown.as_secs_f64();
        assert!(
            (0.2..5.0).contains(&ratio),
            "known/unknown verify ratio out of range: {known:?} vs {unknown:?}"
        );
    }
}
