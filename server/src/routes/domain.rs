//! :2083 domain panel API (post-migration batch 4, BATCH7-DESIGN.md).
//! Every handler resolves its objects against the caller's domain —
//! a session or API key for domain A gets 404s in domain B.

use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::state::AppState;
use crate::types::ErrorResponse;

type ApiErr = (StatusCode, Json<ErrorResponse>);
fn err(code: u16, msg: impl Into<String>) -> ApiErr {
    (
        StatusCode::from_u16(code).unwrap(),
        Json(ErrorResponse::new(code, msg.into())),
    )
}
fn db_err<E: std::fmt::Display>(e: E) -> ApiErr {
    err(500, crate::routes::db_error(e))
}

pub struct DomainCtx {
    domain_id: i32,
    domain: String,
    email: String,
}

fn bearer(headers: &HeaderMap) -> String {
    headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or("")
        .to_string()
}

/// Resolve the caller's domain from a panel session, or (when
/// `allow_key`) from a domain API key.
async fn ctx(state: &AppState, headers: &HeaderMap, allow_key: bool) -> Result<DomainCtx, ApiErr> {
    let token = bearer(headers);
    if let Some(s) = state.domain_sessions.read().unwrap().get(&token) {
        // I-2: reject expired domain-panel sessions (same TTL as admin).
        if s.expires_at > chrono::Utc::now().timestamp() {
            return Ok(DomainCtx {
                domain_id: s.domain_id,
                domain: s.domain.clone(),
                email: s.email.clone(),
            });
        }
    }
    if allow_key && token.starts_with("affkey_") {
        let client = crate::provision_db::connect_db().await.map_err(db_err)?;
        if let Some((domain_id, domain)) = crate::domain_panel::verify_api_key(&client, &token).await {
            return Ok(DomainCtx {
                domain_id,
                domain,
                email: "api-key".to_string(),
            });
        }
    }
    Err(err(401, "Authentication required"))
}

#[derive(Deserialize)]
pub struct LoginPayload {
    pub email: String,
    pub password: String,
}

/// POST /api/v1/domain/login — provisioning email + password.
pub async fn login(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<LoginPayload>,
) -> Result<impl IntoResponse, ApiErr> {
    // F1: throttle by client IP + email before touching the DB.
    let ip = headers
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
        .unwrap_or_else(|| "unknown".to_string());
    let throttle_key = format!("domain|{ip}|{}", payload.email.trim().to_lowercase());
    match state.login_throttle.check(&throttle_key) {
        crate::login_guard::Gate::Locked { retry_after_secs } => {
            return Err(err(
                429,
                format!("Too many failed logins; retry after {retry_after_secs}s"),
            ));
        }
        crate::login_guard::Gate::Allow { delay_ms } if delay_ms > 0 => {
            tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
        }
        _ => {}
    }

    let client = crate::provision_db::connect_db().await.map_err(db_err)?;
    let (domain_id, domain) =
        crate::domain_panel::verify_owner(&client, payload.email.trim(), &payload.password)
            .await
            .ok_or_else(|| {
                state.login_throttle.record_failure(&throttle_key);
                err(401, "Invalid domain credentials")
            })?;
    state.login_throttle.record_success(&throttle_key);
    let token = format!("aff_dom_{}", uuid::Uuid::new_v4().simple());
    let security_token = uuid::Uuid::new_v4().simple().to_string();
    state.domain_sessions.write().unwrap().insert(
        token.clone(),
        crate::types::DomainSession {
            token: token.clone(),
            domain_id,
            domain: domain.clone(),
            email: payload.email.trim().to_string(),
            created_at: chrono::Utc::now().to_rfc3339(),
            expires_at: chrono::Utc::now().timestamp() + crate::types::DOMAIN_SESSION_TTL_SECS,
            security_token: security_token.clone(),
        },
    );
    Ok(Json(json!({
        "status": "success",
        "token": token,
        "security_token": security_token,
        "domain": domain,
        "email": payload.email.trim(),
    })))
}

/// POST /api/v1/domain/logout
pub async fn logout(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, ApiErr> {
    let token = bearer(&headers);
    state.domain_sessions.write().unwrap().remove(&token);
    Ok(Json(json!({ "status": "success" })))
}

/// GET /api/v1/domain/overview
pub async fn overview(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, ApiErr> {
    let c = ctx(&state, &headers, true).await?;
    let client = crate::provision_db::connect_db().await.map_err(db_err)?;
    let mailboxes = crate::provision_db::list_mailboxes(&client, Some(c.domain_id))
        .await
        .map_err(db_err)?;
    let aliases = crate::provision_db::list_aliases(&client, Some(c.domain_id))
        .await
        .map_err(db_err)?;
    let plan_usage = crate::plan_limits::domain_usage(&client, c.domain_id)
        .await
        .map_err(db_err)?;
    Ok(Json(json!({
        "domain": c.domain,
        "email": c.email,
        "mailboxes": mailboxes.len(),
        "aliases": aliases.len(),
        "plan_usage": plan_usage,
    })))
}

fn mailbox_json(m: &crate::provision_db::Mailbox) -> serde_json::Value {
    json!({
        "id": format!("mb_{}", m.id),
        "email": m.email,
        "quota_mb": m.quota_mb,
        "quota_used_mb": m.quota_used_mb,
        "quota_used_bytes": m.quota_used_bytes,
        "active": m.active,
        "created_at": m.created_at.to_rfc3339(),
    })
}

/// GET /api/v1/domain/mailboxes
pub async fn list_mailboxes(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, ApiErr> {
    let c = ctx(&state, &headers, true).await?;
    let client = crate::provision_db::connect_db().await.map_err(db_err)?;
    let list = crate::provision_db::list_mailboxes(&client, Some(c.domain_id))
        .await
        .map_err(db_err)?;
    Ok(Json(json!({ "mailboxes": list.iter().map(mailbox_json).collect::<Vec<_>>() })))
}

#[derive(Deserialize)]
pub struct CreateMailboxPayload {
    pub email: String,
    pub password: String,
    pub quota_mb: Option<i32>,
}

/// POST /api/v1/domain/mailboxes — the address must be in the caller's domain.
pub async fn create_mailbox(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<CreateMailboxPayload>,
) -> Result<axum::response::Response, axum::response::Response> {
    let c = ctx(&state, &headers, false)
        .await
        .map_err(|e| e.into_response())?;
    let email = payload.email.trim().to_lowercase();
    if !crate::routes::valid_email_address(&email) {
        return Err(err(400, "invalid mailbox address").into_response());
    }
    if !email.ends_with(&format!("@{}", c.domain)) {
        return Err(err(403, "mailbox must be inside your domain").into_response());
    }
    if payload.password.len() < 8 {
        return Err(err(400, "password must be at least 8 characters").into_response());
    }
    let quota = payload.quota_mb.unwrap_or(5120) as i64;
    let client = crate::provision_db::connect_db()
        .await
        .map_err(|e| db_err(e).into_response())?;
    // Plan limits: check before anything is written.
    let decision = crate::plan_limits::check_domain_limits(&client, c.domain_id, quota)
        .await
        .map_err(|e| db_err(e).into_response())?;
    if let Some(reason) = decision.deny {
        return Err((
            StatusCode::CONFLICT,
            Json(crate::plan_limits::rejection(reason, &decision.message)),
        )
            .into_response());
    }
    let created = crate::provision_db::create_mailbox(
        &client,
        Some(c.domain_id),
        &email,
        &payload.password,
        quota as i32,
    )
    .await
    .map_err(|e| {
        if e.to_string().contains("duplicate key") {
            err(409, "mailbox already exists")
        } else {
            db_err(e)
        }
        .into_response()
    })?;
    Ok((StatusCode::CREATED, Json(mailbox_json(&created))).into_response())
}

#[derive(Deserialize)]
pub struct PasswordPayload {
    pub password: String,
}

/// PUT /api/v1/domain/mailboxes/{id}/password — own-domain mailboxes only.
pub async fn set_mailbox_password(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(payload): Json<PasswordPayload>,
) -> Result<impl IntoResponse, ApiErr> {
    let c = ctx(&state, &headers, false).await?;
    let db_id = id
        .strip_prefix("mb_")
        .and_then(|s| s.parse::<i32>().ok())
        .ok_or_else(|| err(404, "Mailbox not found"))?;
    if payload.password.len() < 8 {
        return Err(err(400, "password must be at least 8 characters"));
    }
    let client = crate::provision_db::connect_db().await.map_err(db_err)?;
    let mailbox = crate::provision_db::get_mailbox(&client, db_id)
        .await
        .map_err(db_err)?
        .filter(|m| m.domain_id == Some(c.domain_id))
        .ok_or_else(|| err(404, "Mailbox not found"))?;
    crate::provision_db::set_mailbox_password(&client, mailbox.id, &payload.password)
        .await
        .map_err(db_err)?;
    Ok(Json(json!({ "status": "success" })))
}

/// DELETE /api/v1/domain/mailboxes/{id} — own-domain mailboxes only.
/// Session-only (an API key cannot delete mailboxes). A mailbox belonging
/// to another domain is a 404, never a leak. The domain owner's own
/// mailbox cannot be deleted here, so the Workspace Admin login address
/// cannot be removed by accident. DB removal follows the admin delete
/// pattern; the maildir under /var/mail/vhosts is removed best-effort
/// (the backend may lack permission, in which case the mailbox is still
/// gone from the DB and `maildir_removed` reports false).
pub async fn delete_mailbox(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<impl IntoResponse, ApiErr> {
    let c = ctx(&state, &headers, false).await?;
    let db_id = id
        .strip_prefix("mb_")
        .and_then(|s| s.parse::<i32>().ok())
        .ok_or_else(|| err(404, "Mailbox not found"))?;
    let client = crate::provision_db::connect_db().await.map_err(db_err)?;
    let mailbox = crate::provision_db::get_mailbox(&client, db_id)
        .await
        .map_err(db_err)?
        .filter(|m| m.domain_id == Some(c.domain_id))
        .ok_or_else(|| err(404, "Mailbox not found"))?;
    let owner = crate::domain_panel::owner_email(&client, c.domain_id).await;
    if mailbox.email.eq_ignore_ascii_case(&c.email)
        || owner
            .as_deref()
            .is_some_and(|o| mailbox.email.eq_ignore_ascii_case(o))
    {
        return Err(err(
            403,
            "The domain owner mailbox cannot be deleted from Workspace Admin",
        ));
    }
    crate::provision_db::delete_mailbox(&client, mailbox.id)
        .await
        .map_err(db_err)?;
    // Best-effort maildir cleanup, strictly inside this domain's vhost dir.
    let maildir_removed = match mailbox.email.split_once('@') {
        Some((local, domain))
            if domain.eq_ignore_ascii_case(&c.domain)
                && !local.is_empty()
                && !local.contains('/')
                && !local.contains('\\')
                && !local.contains("..") =>
        {
            let path = format!("/var/mail/vhosts/{}/{}", c.domain, local);
            match std::fs::remove_dir_all(&path) {
                Ok(()) => true,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => true,
                Err(e) => {
                    eprintln!(
                        "WARNING: mailbox {} deleted from DB but maildir {} not removed: {}",
                        mailbox.email, path, e
                    );
                    false
                }
            }
        }
        _ => false,
    };
    Ok(Json(json!({
        "status": "success",
        "deleted": format!("mb_{}", mailbox.id),
        "email": mailbox.email,
        "maildir_removed": maildir_removed,
    })))
}

/// GET /api/v1/domain/aliases
pub async fn list_aliases(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, ApiErr> {
    let c = ctx(&state, &headers, true).await?;
    let client = crate::provision_db::connect_db().await.map_err(db_err)?;
    let list = crate::provision_db::list_aliases(&client, Some(c.domain_id))
        .await
        .map_err(db_err)?;
    Ok(Json(json!({
        "aliases": list.iter().map(|a| json!({
            "id": a.id, "source": a.source, "destination": a.destination, "active": a.active
        })).collect::<Vec<_>>()
    })))
}

#[derive(Deserialize)]
pub struct CreateAliasPayload {
    pub source: String,
    pub destination: String,
}

/// POST /api/v1/domain/aliases — the source must be in the caller's domain.
pub async fn create_alias(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<CreateAliasPayload>,
) -> Result<impl IntoResponse, ApiErr> {
    let c = ctx(&state, &headers, false).await?;
    let source = payload.source.trim().to_lowercase();
    let destination = payload.destination.trim().to_lowercase();
    if !crate::routes::valid_email_address(&source) {
        return Err(err(400, "invalid alias source address"));
    }
    if !crate::routes::valid_email_address(&destination) {
        return Err(err(400, "invalid alias destination address"));
    }
    if !source.ends_with(&format!("@{}", c.domain)) {
        return Err(err(403, "alias source must be inside your domain"));
    }
    let client = crate::provision_db::connect_db().await.map_err(db_err)?;
    let created = crate::provision_db::create_alias(
        &client,
        Some(c.domain_id),
        &source,
        &destination,
    )
    .await
    .map_err(|e| {
        if e.to_string().contains("duplicate key") {
            err(409, "alias already exists")
        } else {
            db_err(e)
        }
    })?;
    Ok(Json(json!({
        "id": created.id, "source": created.source,
        "destination": created.destination, "active": created.active
    })))
}

/// DELETE /api/v1/domain/aliases/{id} — own-domain aliases only.
pub async fn delete_alias(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i32>,
) -> Result<impl IntoResponse, ApiErr> {
    let c = ctx(&state, &headers, false).await?;
    let client = crate::provision_db::connect_db().await.map_err(db_err)?;
    let mine = crate::provision_db::list_aliases(&client, Some(c.domain_id))
        .await
        .map_err(db_err)?;
    if !mine.iter().any(|a| a.id == id) {
        return Err(err(404, "Alias not found"));
    }
    crate::provision_db::delete_alias(&client, id)
        .await
        .map_err(db_err)?;
    Ok(Json(json!({ "status": "success" })))
}

/// GET /api/v1/domain/api-keys (session only — keys cannot manage keys)
pub async fn list_api_keys(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, ApiErr> {
    let c = ctx(&state, &headers, false).await?;
    let client = crate::provision_db::connect_db().await.map_err(db_err)?;
    let keys = crate::domain_panel::list_api_keys(&client, c.domain_id)
        .await
        .map_err(db_err)?;
    Ok(Json(json!({
        "api_keys": keys.iter().map(|(id, name, created, used)| json!({
            "id": id, "name": name, "created_at": created, "last_used_at": used
        })).collect::<Vec<_>>()
    })))
}

#[derive(Deserialize)]
pub struct CreateKeyPayload {
    pub name: Option<String>,
}

/// POST /api/v1/domain/api-keys — the raw key is returned exactly once.
pub async fn create_api_key(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<CreateKeyPayload>,
) -> Result<impl IntoResponse, ApiErr> {
    let c = ctx(&state, &headers, false).await?;
    let client = crate::provision_db::connect_db().await.map_err(db_err)?;
    let (id, raw) = crate::domain_panel::create_api_key(
        &client,
        c.domain_id,
        payload.name.as_deref().unwrap_or(""),
    )
    .await
    .map_err(db_err)?;
    Ok(Json(json!({ "id": id, "key": raw, "note": "Store this key now — it is shown only once." })))
}

/// DELETE /api/v1/domain/api-keys/{id}
pub async fn delete_api_key(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i32>,
) -> Result<impl IntoResponse, ApiErr> {
    let c = ctx(&state, &headers, false).await?;
    let client = crate::provision_db::connect_db().await.map_err(db_err)?;
    if !crate::domain_panel::delete_api_key(&client, c.domain_id, id)
        .await
        .map_err(db_err)?
    {
        return Err(err(404, "API key not found"));
    }
    Ok(Json(json!({ "status": "success" })))
}

/// POST /api/v1/domain/mailboxes/{id}/sso — mint a one-time webmail SSO
/// token for a mailbox inside the caller's own domain. Domain sessions
/// only (no API keys, no mailbox sessions), so movement stays downward.
pub async fn mailbox_sso(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<impl IntoResponse, ApiErr> {
    let c = ctx(&state, &headers, false).await?;
    let db_id = id
        .strip_prefix("mb_")
        .and_then(|s| s.parse::<i32>().ok())
        .ok_or_else(|| err(404, "Mailbox not found"))?;

    let email = if crate::provision_db::database_configured() {
        let client = crate::provision_db::connect_db().await.map_err(db_err)?;
        crate::provision_db::get_mailbox(&client, db_id)
            .await
            .map_err(db_err)?
            .filter(|m| m.domain_id == Some(c.domain_id))
            .map(|m| m.email)
            .ok_or_else(|| err(404, "Mailbox not found"))?
    } else {
        let key = format!("mb_{db_id}");
        let mailbox = state.mailboxes.read().unwrap().get(&key).cloned();
        mailbox
            .filter(|m| m.domain_name.eq_ignore_ascii_case(&c.domain))
            .map(|m| m.email)
            .ok_or_else(|| err(404, "Mailbox not found"))?
    };

    let token = format!("sso_{}", uuid::Uuid::new_v4().simple());
    let expires = chrono::Utc::now().timestamp() + 300;
    state.sso_tokens.write().unwrap().insert(
        token.clone(),
        (format!("mb_{db_id}"), email.clone(), expires),
    );
    state
        .impersonation_log
        .write()
        .unwrap()
        .push(crate::types::ImpersonationLog {
            id: format!("imp_{}", uuid::Uuid::new_v4().simple()),
            admin_username: format!("domain-owner:{}", c.email),
            account_id: format!("mb_{db_id}"),
            account_email: email.clone(),
            started_at: chrono::Utc::now().to_rfc3339(),
            ended_at: None,
            reason: "mailbox_sso".to_string(),
        });

    Ok(Json(json!({
        "status": "success",
        "token": token,
        "expires_in": 300,
        "login_url": format!("/sso?token={}", token),
    })))
}

#[derive(Deserialize)]
pub struct SetOwnerPayload {
    pub email: Option<String>,
    pub password: Option<String>,
}

/// POST /api/v1/domains/{id}/owner (and the legacy /admin/domains/{id}/owner)
/// — admin sets or resets the :2083 owner login. {id} is the mail_domains id
/// ("dom_<n>") or the domain name. Email defaults to owner@<domain>; when no
/// password is given a one-time CSPRNG password is generated. The credential
/// is returned once and stored only as a bcrypt hash.
pub async fn admin_set_owner(
    State(_state): State<AppState>,
    Path(id): Path<String>,
    Json(payload): Json<SetOwnerPayload>,
) -> Result<impl IntoResponse, ApiErr> {
    if let Some(p) = payload.password.as_deref() {
        if !p.trim().is_empty() && p.len() < 10 {
            return Err(err(400, "owner password must be at least 10 characters"));
        }
    }
    let client = crate::provision_db::connect_db().await.map_err(db_err)?;
    let db_id = id.strip_prefix("dom_").and_then(|s| s.parse::<i32>().ok());
    let dom = if let Some(did) = db_id {
        crate::provision_db::get_domain_by_id(&client, did).await.map_err(db_err)?
    } else {
        crate::provision_db::get_domain_by_name(&client, &id).await.map_err(db_err)?
    };
    let Some(dom) = dom else {
        return Err(err(404, "Domain not found"));
    };
    let (email, password) = crate::domain_panel::reset_owner(
        &client,
        dom.id,
        &dom.domain,
        payload.email.as_deref(),
        payload.password.as_deref(),
    )
    .await
    .map_err(db_err)?;
    Ok(Json(json!({
        "status": "success",
        "owner_login": { "email": email, "temporary_password": password },
        "note": "Shown once — copy now. The password is stored only as a bcrypt hash and is never returned again.",
    })))
}

/* ------------------------------------------------------------------ */
/* Per-domain DKIM (P4, plan item 4)                                   */
/* ------------------------------------------------------------------ */

/// The live Rspamd signing selector. Rspamd's dkim_signing.conf signs with
/// selector "affin"; the key file is /var/lib/rspamd/dkim/<domain>.affin.key.
/// This is the selector the customer must publish and the one mail validates
/// against, so it is NOT configurable per request.
pub(crate) const DKIM_LIVE_SELECTOR: &str = "affin";

/// Real DNS TXT lookup over Google DoH. `Err` means the resolver could not be
/// reached (state unknown); `Ok(empty)` means the name has no TXT (missing).
async fn dns_txt(host: &str) -> Result<Vec<String>, ()> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(6))
        .build()
        .map_err(|_| ())?;
    let resp = client
        .get("https://dns.google/resolve")
        .query(&[("name", host), ("type", "TXT")])
        .send()
        .await
        .map_err(|_| ())?;
    let v: Value = resp.json().await.map_err(|_| ())?;
    Ok(v.get("Answer")
        .and_then(|a| a.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|a| a.get("data").and_then(|d| d.as_str()).map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default())
}

fn txt_bare(v: &str) -> String {
    v.replace('"', "").replace(' ', "").replace('\n', "")
}

/// Build the DKIM state for one domain. Reads only its OWN `affin` key file —
/// never any other domain's. The public key is derived from that live file so
/// the advertised record always matches what Rspamd signs with. The private
/// key is never placed in the returned JSON.
pub(crate) async fn dkim_state_value(domain: &str) -> Value {
    let selector = DKIM_LIVE_SELECTOR;
    let pem = crate::security_keys::read_dkim_key_file(domain, selector).unwrap_or_default();
    let public_key = if pem.trim().is_empty() {
        String::new()
    } else {
        crate::security_keys::public_key_from_pem(&pem)
    };

    if public_key.is_empty() {
        return json!({
            "domain": domain,
            "selector": selector,
            "enabled": false,
            "dns_host": Value::Null,
            "dns_record": Value::Null,
            "public_key": Value::Null,
            "verification": "unsigned",
            "verification_detail": "No signing key is installed for this domain yet.",
        });
    }

    let host = format!("{}._domainkey.{}", selector, domain);
    let record = crate::security_keys::dkim_dns_record(&public_key);
    let (verification, detail) = match dns_txt(&host).await {
        Err(_) => ("unknown", "DNS resolver unreachable — publication unknown.".to_string()),
        Ok(recs) if recs.iter().any(|r| txt_bare(r).contains(&public_key)) => {
            ("verified", "Published TXT matches the signing key.".to_string())
        }
        Ok(recs) if recs.is_empty() => {
            ("missing", format!("No TXT record found at {}.", host))
        }
        Ok(_) => (
            "mismatch",
            format!("A TXT record exists at {} but does not match the signing key.", host),
        ),
    };

    json!({
        "domain": domain,
        "selector": selector,
        "enabled": true,
        "dns_host": host,
        "dns_record": record,
        "public_key": public_key,
        "verification": verification,
        "verification_detail": detail,
    })
}

/// GET /api/v1/domain/dkim — current DKIM state for the caller's OWN domain:
/// selector, whether a signing key exists, the TXT record to publish, and a
/// live DNS verification of that record. Session only.
pub async fn dkim_state(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, ApiErr> {
    let c = ctx(&state, &headers, false).await?;
    Ok(Json(dkim_state_value(&c.domain).await))
}

/// Install a fresh DKIM key for `domain` on the live Rspamd path: generate,
/// write the dated-selector file, atomically replace the live `affin` key
/// (/var/lib/rspamd/dkim/<domain>.affin.key), then mirror into the parallel
/// `domains` table. Shared by the Workspace Admin rotate below and the
/// Server Admin rotate (security.rs) so both panels drive the same signer.
/// Idempotent intent: when no key exists this is the enable, when one exists
/// it rotates. The old key is never removed first, so the domain is never
/// left unsigned. The returned JSON is `dkim_state_value` plus status/note;
/// the private key is never placed in it.
pub(crate) async fn rotate_dkim_key(domain: &str) -> Result<Value, String> {
    // 1. Generate the new keypair. Nothing is touched yet.
    let key = crate::security_keys::generate_dkim_keypair(domain, "affinmail");
    if key.private_key_pem.trim().is_empty() || key.public_key.is_empty() {
        return Err(
            "DKIM key generation failed — the existing key was left in place".to_string(),
        );
    }

    // 2. Write the dated-selector file under its own (new) name.
    crate::security_keys::write_dkim_key_file(domain, &key.selector, &key.private_key_pem)
        .map_err(|e| format!("failed to install DKIM key: {e}"))?;

    // 3. Atomically replace the live `affin` key. Until this succeeds the old
    //    key is still the one Rspamd signs with.
    crate::security_keys::write_dkim_key_file(domain, DKIM_LIVE_SELECTOR, &key.private_key_pem)
        .map_err(|e| format!("failed to install live DKIM key: {e}"))?;

    // 4. Mirror into the parallel `domains` table so the admin panel agrees.
    //    Best-effort: the key is already live, so a mirror failure must not
    //    report the rotation as failed (the domain remains signed).
    if crate::provision_db::database_configured() {
        match crate::provision_db::connect_db().await {
            Ok(client) => {
                if let Err(e) = crate::provision_db::upsert_domain_dkim(
                    &client,
                    domain,
                    &key.selector,
                    &key.public_key,
                    &key.private_key_pem,
                )
                .await
                {
                    eprintln!("WARNING: DKIM key installed for {} but domains mirror failed: {}", domain, e);
                }
            }
            Err(e) => eprintln!("WARNING: DKIM key installed for {} but DB connect failed: {}", domain, e),
        }
    }

    let mut body = dkim_state_value(domain).await;
    body["status"] = json!("success");
    body["note"] = json!("Publish the TXT record below at your DNS provider. Verification is live and will turn verified once it propagates.");
    Ok(body)
}

/// POST /api/v1/domain/dkim/rotate — install a fresh DKIM key for the caller's
/// OWN domain (see `rotate_dkim_key`). Session only.
pub async fn dkim_rotate(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, ApiErr> {
    let c = ctx(&state, &headers, false).await?;
    let body = rotate_dkim_key(&c.domain).await.map_err(|e| err(500, e))?;
    Ok(Json(body))
}

/* ---------- organization branding (Workspace Admin) ---------- */

fn branding_json(domain: &str, b: &crate::branding::Branding) -> Value {
    json!({
        "domain": domain,
        "brand_name": b.brand_name,
        "logo": b.logo,
        "favicon": b.favicon,
        "footer_text": b.footer_text,
        "effective_name": b.effective_name(),
        "is_custom": b.is_custom(),
    })
}

/// GET /api/v1/domain/branding — own domain only (session).
pub async fn get_branding(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, ApiErr> {
    let c = ctx(&state, &headers, false).await?;
    let client = crate::provision_db::connect_db().await.map_err(db_err)?;
    let b = crate::branding::get_for_domain(&client, c.domain_id)
        .await
        .map_err(|e| err(500, e))?;
    Ok(Json(branding_json(&c.domain, &b)))
}

#[derive(Deserialize)]
pub struct BrandingPayload {
    pub brand_name: Option<String>,
    pub logo: Option<String>,
    pub favicon: Option<String>,
    pub footer_text: Option<String>,
}

/// PUT /api/v1/domain/branding — own domain only (session, not API key).
/// Full replace: omitted/empty fields fall back to AffinMail defaults.
pub async fn put_branding(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<BrandingPayload>,
) -> Result<impl IntoResponse, ApiErr> {
    let c = ctx(&state, &headers, false).await?;
    let b = crate::branding::validate_branding(crate::branding::Branding {
        brand_name: payload.brand_name,
        logo: payload.logo,
        favicon: payload.favicon,
        footer_text: payload.footer_text,
    })
    .map_err(|e| err(400, e))?;
    let client = crate::provision_db::connect_db().await.map_err(db_err)?;
    crate::branding::set_for_domain(&client, c.domain_id, &b)
        .await
        .map_err(|e| err(500, e))?;
    Ok(Json(branding_json(&c.domain, &b)))
}

/// DELETE /api/v1/domain/branding — reset own domain to AffinMail defaults.
pub async fn delete_branding(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, ApiErr> {
    let c = ctx(&state, &headers, false).await?;
    let client = crate::provision_db::connect_db().await.map_err(db_err)?;
    crate::branding::reset_for_domain(&client, c.domain_id)
        .await
        .map_err(|e| err(500, e))?;
    Ok(Json(branding_json(
        &c.domain,
        &crate::branding::Branding::default(),
    )))
}

/// GET /jmap/branding — webmail user (Basic mailbox auth, same as /jmap)
/// reads their own domain's branding after login. No domain parameter is
/// accepted, so a user can only ever see their own organization's brand.
pub async fn webmail_branding(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, ApiErr> {
    let (email, _password) =
        crate::jmap::authenticate_credentials_with_state(&state, &headers)
            .await
            .ok_or_else(|| err(401, "Authentication required"))?;
    let client = crate::provision_db::connect_db().await.map_err(db_err)?;
    let b = crate::branding::get_for_email_domain(&client, &email)
        .await
        .map_err(|e| err(500, e))?;
    let domain = email.rsplit('@').next().unwrap_or("").to_string();
    Ok(Json(branding_json(&domain, &b)))
}
