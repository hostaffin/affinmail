use crate::state::AppState;
use crate::types::ErrorResponse;
use axum::{
    extract::State,
    http::StatusCode,
    response::IntoResponse,
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Deserialize)]
pub struct LoginPayload {
    pub username: Option<String>,
    pub password: Option<String>,
}

#[derive(Deserialize)]
pub struct SsoTokenPayload {
    pub account_id: Option<String>,
    pub email: Option<String>,
    pub redirect_to: Option<String>,
}

#[derive(Deserialize)]
pub struct DomainSsoTokenPayload {
    pub domain: Option<String>,
    pub domain_id: Option<i32>,
}

#[derive(Deserialize)]
pub struct SsoExchangePayload {
    pub token: Option<String>,
}

/// Best-effort client IP for the login log (F-008).
fn client_ip(headers: &axum::http::HeaderMap) -> String {
    headers
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(',').next())
        .map(|s| s.trim().to_string())
        .or_else(|| {
            headers
                .get("x-real-ip")
                .and_then(|v| v.to_str().ok())
                .map(|s| s.to_string())
        })
        .unwrap_or_else(|| "unknown".to_string())
}

fn client_ua(headers: &axum::http::HeaderMap) -> String {
    headers
        .get("user-agent")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("unknown")
        .to_string()
}

pub async fn admin_login(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Json(payload): Json<LoginPayload>,
) -> Result<impl IntoResponse, (StatusCode, Json<ErrorResponse>)> {
    let u = payload.username.unwrap_or_default();
    let p = payload.password.unwrap_or_default();
    let ip = client_ip(&headers);
    let ua = client_ua(&headers);

    // F1: throttle by client IP + username before doing any work.
    let throttle_key = format!("panel|{ip}|{u}");
    match state.login_throttle.check(&throttle_key) {
        crate::login_guard::Gate::Locked { retry_after_secs } => {
            return Err((
                StatusCode::TOO_MANY_REQUESTS,
                Json(ErrorResponse::new(
                    429,
                    format!("Too many failed logins; retry after {retry_after_secs}s"),
                )),
            ));
        }
        crate::login_guard::Gate::Allow { delay_ms } if delay_ms > 0 => {
            tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
        }
        _ => {}
    }

    // Post-migration batch 3: real verification against panel_admins
    // (bcrypt). No in-code fallback — an empty table means login is closed.
    let verified_role = if crate::provision_db::database_configured() {
        match crate::provision_db::connect_db().await {
            Ok(c) => crate::panel_auth::verify_login(&c, &u, &p).await,
            Err(_) => None,
        }
    } else {
        None
    };
    if let Some(role) = verified_role {
        state.login_throttle.record_success(&throttle_key);
        let token = format!("aff_adm_{}", uuid::Uuid::new_v4().simple());
        let security_token = uuid::Uuid::new_v4().simple().to_string();
        let ts = chrono::Utc::now().to_rfc3339();

        // F-008: record the login + keep the session for the force-logout list.
        state.login_log.write().unwrap().push(crate::types::LoginEvent {
            ts: ts.clone(),
            username: crate::types::sanitize_login_username(&u),
            ip: ip.clone(),
            user_agent: ua.clone(),
            method: "password".to_string(),
            success: true,
        });
        state.admin_sessions.write().unwrap().insert(
            token.clone(),
            crate::types::AdminSession {
                id: uuid::Uuid::new_v4().simple().to_string(),
                token: token.clone(),
                username: crate::types::sanitize_login_username(&u),
                ip,
                created_at: ts,
                expires_at: chrono::Utc::now().timestamp() + 86400,
                security_token: security_token.clone(),
            },
        );

        Ok(Json(json!({
            "status": "success",
            "token": token,
            "security_token": security_token,
            "role": role,
            "expires_in": 86400,
            "user": {
                "username": u,
                "role": role
            }
        })))
    } else {
        state.login_throttle.record_failure(&throttle_key);
        state.login_log.write().unwrap().push(crate::types::LoginEvent {
            ts: chrono::Utc::now().to_rfc3339(),
            username: crate::types::sanitize_login_username(&u),
            ip,
            user_agent: ua,
            method: "password".to_string(),
            success: false,
        });
        Err((
            StatusCode::UNAUTHORIZED,
            Json(ErrorResponse::new(401, "Invalid administrator credentials")),
        ))
    }
}

pub async fn sso_token(
    State(state): State<AppState>,
    Json(payload): Json<SsoTokenPayload>,
) -> Result<impl IntoResponse, (StatusCode, Json<ErrorResponse>)> {
    // Resolve the mailbox by in-memory account id (legacy prototype) or by
    // email (real DB mailboxes listed in the admin panel).
    let (account_id, email) = match (payload.account_id, payload.email) {
        (Some(id), _) if !id.is_empty() => {
            let accounts = state.accounts.read().unwrap();
            match accounts.get(&id) {
                Some(a) => (a.id.clone(), a.admin_email.clone()),
                None => {
                    return Err((
                        StatusCode::NOT_FOUND,
                        Json(ErrorResponse::new(404, "Account not found")),
                    ))
                }
            }
        }
        (_, Some(address)) if !address.is_empty() => {
            let address = address.trim().to_lowercase();
            let found = if crate::provision_db::database_configured() {
                match crate::provision_db::connect_db().await {
                    Ok(client) => crate::provision_db::get_mailbox_by_email(&client, &address)
                        .await
                        .ok()
                        .flatten()
                        .map(|m| format!("mb_{}", m.id)),
                    Err(_) => None,
                }
            } else {
                state
                    .mailboxes
                    .read()
                    .unwrap()
                    .values()
                    .find(|m| m.email.eq_ignore_ascii_case(&address))
                    .map(|m| m.id.clone())
            };
            match found {
                Some(id) => (id, address),
                None => {
                    return Err((
                        StatusCode::NOT_FOUND,
                        Json(ErrorResponse::new(404, "Mailbox not found")),
                    ))
                }
            }
        }
        _ => {
            return Err((
                StatusCode::BAD_REQUEST,
                Json(ErrorResponse::new(
                    400,
                    "Missing account_id or email parameter",
                )),
            ))
        }
    };

    let token = format!("sso_{}", uuid::Uuid::new_v4().simple());
    let now = chrono::Utc::now().timestamp();
    let expires = now + 300; // one-time, 5-minute TTL

    state
        .sso_tokens
        .write()
        .unwrap()
        .insert(token.clone(), (account_id, email, expires));

    let redirect = payload.redirect_to.unwrap_or_else(|| "webmail".to_string());
    let signed_url = format!("/sso?token={}&target={}", token, redirect);

    Ok(Json(json!({
        "status": "success",
        "token": token,
        "expires_in": 300,
        "login_url": signed_url
    })))
}

/// POST /api/v1/auth/sso-domain-token — admin mints a one-time token that
/// lands the browser on :2083 as the domain owner (downward only).
pub async fn sso_domain_token(
    State(state): State<AppState>,
    Json(payload): Json<DomainSsoTokenPayload>,
) -> Result<impl IntoResponse, (StatusCode, Json<ErrorResponse>)> {
    let db_err = |e: String| {
        eprintln!("sso_domain_token: database error: {e}");
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(ErrorResponse::new(500, "database error")),
        )
    };

    let (domain_id, domain) = if crate::provision_db::database_configured() {
        let client = crate::provision_db::connect_db()
            .await
            .map_err(|e| db_err(e.to_string()))?;
        let resolved = match payload.domain_id {
            Some(id) => crate::provision_db::get_domain_by_id(&client, id)
                .await
                .ok()
                .flatten(),
            None => match payload.domain.as_deref() {
                Some(name) if !name.trim().is_empty() => {
                    crate::provision_db::get_domain_by_name(&client, name.trim())
                        .await
                        .ok()
                        .flatten()
                }
                _ => None,
            },
        };
        match resolved {
            Some(d) => (d.id, d.domain),
            None => {
                return Err((
                    StatusCode::NOT_FOUND,
                    Json(ErrorResponse::new(404, "Domain not found")),
                ))
            }
        }
    } else {
        // In-memory fallback (no database configured).
        let name = payload
            .domain
            .as_deref()
            .unwrap_or_default()
            .trim()
            .to_lowercase();
        if name.is_empty() {
            return Err((
                StatusCode::BAD_REQUEST,
                Json(ErrorResponse::new(400, "Missing domain parameter")),
            ));
        }
        let found = state
            .domains
            .read()
            .unwrap()
            .values()
            .find(|d| d.domain_name.eq_ignore_ascii_case(&name))
            .cloned();
        match found {
            Some(d) => (0i32, d.domain_name),
            None => {
                return Err((
                    StatusCode::NOT_FOUND,
                    Json(ErrorResponse::new(404, "Domain not found")),
                ))
            }
        }
    };

    let owner_email = if crate::provision_db::database_configured() {
        match crate::provision_db::connect_db().await {
            Ok(client) => crate::domain_panel::owner_email(&client, domain_id).await,
            Err(_) => None,
        }
    } else {
        None
    }
    .unwrap_or_else(|| format!("owner@{domain}"));

    let token = format!("dsso_{}", uuid::Uuid::new_v4().simple());
    let expires = chrono::Utc::now().timestamp() + 300;
    state.domain_sso_tokens.write().unwrap().insert(
        token.clone(),
        (domain_id, domain.clone(), owner_email.clone(), expires),
    );
    state
        .impersonation_log
        .write()
        .unwrap()
        .push(crate::types::ImpersonationLog {
            id: format!("imp_{}", uuid::Uuid::new_v4().simple()),
            admin_username: "admin".to_string(),
            account_id: format!("dom_{domain_id}"),
            account_email: owner_email.clone(),
            started_at: chrono::Utc::now().to_rfc3339(),
            ended_at: None,
            reason: "domain_panel_sso".to_string(),
        });

    Ok(Json(json!({
        "status": "success",
        "token": token,
        "domain": domain,
        "expires_in": 300,
        "login_url": format!("/?sso_token={}", token),
    })))
}

/// POST /api/v1/auth/sso-domain-exchange — public: consume a one-time
/// domain-owner SSO token and return a :2083 domain session.
pub async fn sso_domain_exchange(
    State(state): State<AppState>,
    Json(payload): Json<SsoExchangePayload>,
) -> Result<Json<Value>, (StatusCode, Json<ErrorResponse>)> {
    let token = match payload.token {
        Some(t) if !t.is_empty() => t,
        _ => {
            return Err((
                StatusCode::BAD_REQUEST,
                Json(ErrorResponse::new(400, "Missing token")),
            ))
        }
    };

    // Atomic single-use consume: remove under the lock before any await.
    let looked_up = {
        let mut tokens = state.domain_sso_tokens.write().unwrap();
        tokens.remove(&token)
    };
    if let Some((domain_id, domain, email, expires)) = looked_up {
        if chrono::Utc::now().timestamp() <= expires {
            let session_token = format!("aff_dom_{}", uuid::Uuid::new_v4().simple());
            let security_token = uuid::Uuid::new_v4().simple().to_string();
            state.domain_sessions.write().unwrap().insert(
                session_token.clone(),
                crate::types::DomainSession {
                    token: session_token.clone(),
                    domain_id,
                    domain: domain.clone(),
                    email: email.clone(),
                    created_at: chrono::Utc::now().to_rfc3339(),
                    expires_at: chrono::Utc::now().timestamp()
                        + crate::types::DOMAIN_SESSION_TTL_SECS,
                    security_token: security_token.clone(),
                },
            );
            if let Some(entry) = state
                .impersonation_log
                .write()
                .unwrap()
                .iter_mut()
                .rev()
                .find(|i| i.account_id == format!("dom_{domain_id}") && i.ended_at.is_none())
            {
                entry.ended_at = Some(chrono::Utc::now().to_rfc3339());
            }
            return Ok(Json(json!({
                "status": "success",
                "token": session_token,
                "security_token": security_token,
                "domain": domain,
                "email": email,
                "impersonated": true,
            })));
        }
    }

    Err((
        StatusCode::UNAUTHORIZED,
        Json(ErrorResponse::new(401, "Invalid or expired SSO token")),
    ))
}

pub async fn sso_exchange(
    State(state): State<AppState>,
    Json(payload): Json<SsoExchangePayload>,
) -> Result<Json<Value>, (StatusCode, Json<ErrorResponse>)> {
    let token = match payload.token {
        Some(t) if !t.is_empty() => t,
        _ => {
            return Err((
                StatusCode::BAD_REQUEST,
                Json(ErrorResponse::new(400, "Missing token")),
            ))
        }
    };

    // Remove the single-use token, releasing the lock before any await.
    let looked_up = {
        let mut sso = state.sso_tokens.write().unwrap();
        sso.remove(&token)
    };
    if let Some((acct_id, email, expires)) = looked_up {
        let now = chrono::Utc::now().timestamp();
        if now <= expires {
            let session_token = format!("aff_cli_{}", uuid::Uuid::new_v4().simple());
            // F-034: close the impersonation audit entry opened by
            // provision_sso_token for this account (most recent open entry).
            if let Some(entry) = state
                .impersonation_log
                .write()
                .unwrap()
                .iter_mut()
                .rev()
                .find(|i| i.account_id == acct_id && i.ended_at.is_none())
            {
                entry.ended_at = Some(chrono::Utc::now().to_rfc3339());
            }
            // F7: never return the recoverable mailbox password. The caller
            // gets a scoped, short-lived session token only. The vault is
            // intentionally NOT read here (JMAP resolves it server-side).
            // I-1: register the token so JMAP accepts it as passwordless auth.
            state
                .sso_sessions
                .write()
                .unwrap()
                .insert(session_token.clone(), (email.clone(), now + 86400));
            return Ok(Json(json!({
                "status": "success",
                "session_token": session_token,
                "account_id": acct_id,
                "expires_in": 86400,
                "data": {
                    "email": email,
                    "password_available": false,
                }
            })));
        }
    }

    Err((
        StatusCode::UNAUTHORIZED,
        Json(ErrorResponse::new(401, "Invalid or expired SSO token")),
    ))
}

pub async fn admin_logout(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
) -> impl IntoResponse {
    // Drop the admin session so force-logout lists stay accurate.
    if let Some(auth) = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
    {
        state.admin_sessions.write().unwrap().remove(auth);
    }
    Json(json!({
        "status": "success",
        "message": "Logged out successfully"
    }))
}

#[derive(Deserialize)]
pub struct CreateAdminPayload {
    pub username: String,
    pub password: String,
    pub role: Option<String>,
}

/// POST /api/v1/admin/admins — create a panel admin (protected route).
pub async fn create_admin(
    State(_state): State<AppState>,
    Json(payload): Json<CreateAdminPayload>,
) -> Result<impl IntoResponse, (StatusCode, Json<ErrorResponse>)> {
    if payload.username.trim().is_empty() || payload.password.len() < 10 {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(ErrorResponse::new(
                400,
                "username required; password must be at least 10 characters",
            )),
        ));
    }
    let client = crate::provision_db::connect_db().await.map_err(|e| {
        eprintln!("create_admin: database connect failed: {e}");
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(ErrorResponse::new(500, "database error")),
        )
    })?;
    crate::panel_auth::create_admin(
        &client,
        payload.username.trim(),
        &payload.password,
        payload.role.as_deref().unwrap_or("Super Admin"),
    )
    .await
    .map_err(|e| {
        if e.contains("duplicate key") {
            eprintln!("create_admin: duplicate username: {e}");
            (StatusCode::CONFLICT, Json(ErrorResponse::new(409, "username already exists")))
        } else {
            eprintln!("create_admin: could not create admin: {e}");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ErrorResponse::new(500, "could not create admin")),
            )
        }
    })?;
    Ok(Json(json!({ "status": "success", "username": payload.username.trim() })))
}

#[derive(Deserialize)]
pub struct ChangePasswordPayload {
    pub current_password: String,
    pub new_password: String,
}

/// POST /api/v1/auth/change-password — the session owner changes their
/// own panel password (the ADMIN_TOKEN cannot, it has no username).
pub async fn change_password(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Json(payload): Json<ChangePasswordPayload>,
) -> Result<impl IntoResponse, (StatusCode, Json<ErrorResponse>)> {
    let username = crate::panel_auth::session_username(&state, &headers).ok_or((
        StatusCode::UNAUTHORIZED,
        Json(ErrorResponse::new(401, "A panel session is required")),
    ))?;
    if payload.new_password.len() < 10 {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(ErrorResponse::new(
                400,
                "new password must be at least 10 characters",
            )),
        ));
    }
    let client = crate::provision_db::connect_db().await.map_err(|e| {
        eprintln!("change_password: database connect failed: {e}");
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(ErrorResponse::new(500, "database error")),
        )
    })?;
    crate::panel_auth::change_password(
        &client,
        &username,
        &payload.current_password,
        &payload.new_password,
    )
    .await
    .map_err(|e| {
        (
            StatusCode::BAD_REQUEST,
            Json(ErrorResponse::new(400, e)),
        )
    })?;
    Ok(Json(json!({ "status": "success" })))
}
