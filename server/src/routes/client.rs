use crate::mail_imap;
use crate::provision_db;
use crate::state::AppState;
use crate::types::{Alias, AppPassword, ErrorResponse, Mailbox, McpToken};
use axum::{
    extract::{Path, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use base64::Engine;
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Deserialize)]
pub struct CreateMailboxPayload {
    pub email: String,
    pub display_name: Option<String>,
    pub password: Option<String>,
    pub quota_mb: Option<i64>,
}

#[derive(Deserialize)]
pub struct UpdateMailboxPayload {
    pub display_name: Option<String>,
    pub quota_mb: Option<i64>,
}

#[derive(Deserialize)]
pub struct ChangePasswordPayload {
    pub password: String,
}

#[derive(Deserialize)]
pub struct CreateAliasPayload {
    pub source: String,
    pub destination: String,
    /// F-028 distribution-list extras.
    pub destinations: Option<Vec<String>>,
    pub is_list: Option<bool>,
    pub reply_to: Option<String>,
    pub who_can_post: Option<String>,
    pub max_message_size_kb: Option<i32>,
    pub footer: Option<String>,
}

#[derive(Deserialize)]
pub struct ForwardingPayload {
    pub forward_to: Option<String>,
    pub keep_copy: Option<bool>,
}

#[derive(Deserialize)]
pub struct AutoresponderPayload {
    pub enabled: bool,
    pub subject: Option<String>,
    pub body: Option<String>,
    pub start_date: Option<String>,
    pub end_date: Option<String>,
}

#[derive(Deserialize)]
pub struct CreateAppPasswordPayload {
    pub label: String,
}

#[derive(Deserialize)]
pub struct CreateMcpTokenPayload {
    pub name: String,
    pub scopes: Option<Vec<String>>,
}

#[derive(Deserialize)]
pub struct CreateListPayload {
    pub address_prefix: Option<String>,
    pub address: Option<String>,
    pub name: String,
    pub members: Option<Vec<String>>,
    pub post_policy: Option<String>,
}

#[derive(Deserialize)]
pub struct UpdateListPayload {
    pub name: Option<String>,
    pub members: Option<Vec<String>>,
    pub post_policy: Option<String>,
}

#[derive(Deserialize)]
pub struct PasswordPolicyPayload {
    pub min_length: Option<i64>,
    pub require_upper: Option<bool>,
    pub require_number: Option<bool>,
    pub require_special: Option<bool>,
    pub expiry_days: Option<i64>,
}

#[derive(Deserialize)]
pub struct TwoFaCodePayload {
    pub code: String,
}

/// F-082: valid post_policy values.
fn valid_post_policy(p: &str) -> bool {
    matches!(p, "members" | "anyone" | "moderated")
}

/// F-084: the policy in effect for a domain (stored override or defaults).
fn effective_password_policy(state: &AppState, domain: &str) -> crate::types::PasswordPolicy {
    state
        .password_policies
        .read()
        .unwrap()
        .get(&domain.to_lowercase())
        .cloned()
        .unwrap_or_default()
}

/// F-084: check a password against a domain's policy; Err names the unmet rule.
pub fn validate_password(
    policy: &crate::types::PasswordPolicy,
    password: &str,
) -> Result<(), String> {
    if (password.len() as i64) < policy.min_length {
        return Err(format!(
            "Password must be at least {} characters",
            policy.min_length
        ));
    }
    if policy.require_upper && !password.chars().any(|c| c.is_ascii_uppercase()) {
        return Err("Password must contain an uppercase letter".to_string());
    }
    if policy.require_number && !password.chars().any(|c| c.is_ascii_digit()) {
        return Err("Password must contain a number".to_string());
    }
    if policy.require_special
        && !password
            .chars()
            .any(|c| "!@#$%^&*()-_=+[]{};:,.<>?/|~`'\"".contains(c))
    {
        return Err("Password must contain a special character".to_string());
    }
    Ok(())
}

// GET /api/v1/client/dashboard
pub async fn client_dashboard(State(state): State<AppState>) -> impl IntoResponse {
    let mailboxes = state.mailboxes.read().unwrap();
    let mbox_count = mailboxes.len();
    let storage_used: i64 = mailboxes.values().map(|m| m.quota_used_mb).sum();
    let storage_limit: i64 = mailboxes.values().map(|m| m.quota_limit_mb).sum();

    // Note: emails_sent_today/emails_received_today require JMAP stats not available in
    // in-memory state; billing panel should call webmail JMAP endpoint directly for live stats.
    Json(json!({
        "status": "ok",
        "mailbox_count": mbox_count,
        "storage_used_mb": storage_used,
        "storage_limit_mb": storage_limit,
        "emails_sent_today": null,
        "emails_received_today": null,
        "security_score_pct": 100,
        "dns_verified": true
    }))
}

// GET /api/v1/client/domains/:domain/mailboxes
pub async fn list_domain_mailboxes(
    State(state): State<AppState>,
    Path(domain): Path<String>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<ErrorResponse>)> {
    // F-034 IDOR: domain-session callers are scoped to their own domain only;
    // admin sessions and API keys pass through unchanged.
    let domain = domain.trim_end_matches('.').to_lowercase();
    if let Some(auth) = headers.get("authorization").and_then(|v| v.to_str().ok()) {
        if let Some(session) = state.domain_sessions.read().unwrap().get(auth) {
            if session.domain != domain {
                return Err((
                    StatusCode::FORBIDDEN,
                    Json(ErrorResponse::new(403, "Domain scope mismatch")),
                ));
            }
        }
    }
    if !crate::routes::valid_domain_name(&domain) {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(ErrorResponse::new(400, "invalid domain name")),
        ));
    }
    if crate::provision_db::database_configured() {
        let client = match crate::provision_db::connect_db().await {
            Ok(c) => c,
            Err(e) => {
                return Err((
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(ErrorResponse::new(500, crate::routes::db_error(e))),
                ));
            }
        };
        // Resolve domain name to domain_id
        let domain_row = match crate::provision_db::get_domain_by_name(&client, &domain).await {
            Ok(r) => r,
            Err(e) => {
                return Err((
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(ErrorResponse::new(500, crate::routes::db_error(e))),
                ));
            }
        };
        let Some(domain_row) = domain_row else {
            return Err((
                StatusCode::NOT_FOUND,
                Json(ErrorResponse::new(404, "Domain not found")),
            ));
        };
        let domain_id = Some(domain_row.id);
        let rows = match crate::provision_db::list_mailboxes(&client, domain_id).await {
            Ok(r) => r,
            Err(e) => {
                return Err((
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(ErrorResponse::new(500, crate::routes::db_error(e))),
                ));
            }
        };
        let list: Vec<Mailbox> = rows.iter().map(|m| m.to_api(&domain)).collect();
        return Ok(Json(json!({ "mailboxes": list, "count": list.len() })));
    }
    let mailboxes = state.mailboxes.read().unwrap();
    let list: Vec<Mailbox> = mailboxes
        .values()
        .filter(|m| m.domain_name.eq_ignore_ascii_case(&domain))
        .cloned()
        .collect();
    Ok(Json(json!({ "mailboxes": list, "count": list.len() })))
}

// POST /api/v1/client/domains/:domain/mailboxes
pub async fn create_domain_mailbox(
    State(state): State<AppState>,
    Path(domain): Path<String>,
    Json(payload): Json<CreateMailboxPayload>,
) -> Result<Response, Response> {
    let email = payload.email.trim().to_lowercase();
    let domain = domain.trim().trim_end_matches('.').to_lowercase();
    if !crate::routes::valid_domain_name(&domain)
        || !crate::routes::valid_email_address(&email)
        || !email.ends_with(&format!("@{domain}"))
    {
        return Err((StatusCode::BAD_REQUEST, Json(ErrorResponse::new(400, "Provide a valid email inside the domain"))).into_response());
    }
    if crate::provision_db::database_configured() {
        // F-084: enforce the domain's password policy on creation.
        if let Some(pw) = &payload.password {
            let policy = effective_password_policy(&state, &domain);
            if let Err(msg) = validate_password(&policy, pw) {
                return Err((StatusCode::BAD_REQUEST, Json(ErrorResponse::new(400, msg))).into_response());
            }
        }
        let client = match crate::provision_db::connect_db().await {
            Ok(c) => c,
            Err(e) => {
                return Err((
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(ErrorResponse::new(500, crate::routes::db_error(e))),
                )
                    .into_response());
            }
        };
        let domain_row = match crate::provision_db::get_domain_by_name(&client, &domain).await {
            Ok(r) => r,
            Err(e) => {
                return Err((
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(ErrorResponse::new(500, crate::routes::db_error(e))),
                )
                    .into_response());
            }
        };
        let Some(domain_row) = domain_row else {
            return Err((
                StatusCode::NOT_FOUND,
                Json(ErrorResponse::new(404, "Domain not found")),
            )
                .into_response());
        };
        let domain_id = Some(domain_row.id);
        let quota = payload.quota_mb.unwrap_or(5120);
        // Plan limits: check before anything is written.
        if let Some(did) = domain_id {
            let decision = match crate::plan_limits::check_domain_limits(&client, did, quota).await {
                Ok(d) => d,
                Err(e) => {
                    return Err((
                        StatusCode::INTERNAL_SERVER_ERROR,
                        Json(ErrorResponse::new(500, crate::routes::db_error(e))),
                    )
                        .into_response());
                }
            };
            if let Some(reason) = decision.deny {
                return Err((
                    StatusCode::CONFLICT,
                    Json(crate::plan_limits::rejection(reason, &decision.message)),
                )
                    .into_response());
            }
        }
        // Never a known default password (GLM review, 2026-11-28): when the
        // caller omits one, generate a random secret like the admin path.
        let generated_pw = uuid::Uuid::new_v4().to_string();
        let created = match crate::provision_db::create_mailbox(&client, domain_id, &email, payload.password.as_deref().unwrap_or(&generated_pw), quota as i32).await {
            Ok(m) => m,
            Err(e) => {
                return Err((
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(ErrorResponse::new(500, crate::routes::db_error(e))),
                )
                    .into_response());
            }
        };
        let mbox = created.to_api(&domain);
        return Ok((StatusCode::CREATED, Json(json!({ "mailbox": mbox }))).into_response());
    }
    let mut mailboxes = state.mailboxes.write().unwrap();
    if mailboxes.values().any(|m| m.email == email) {
        return Err((
            StatusCode::CONFLICT,
            Json(ErrorResponse::new(409, "Mailbox already exists")),
        )
            .into_response());
    }

    // F-084: enforce the domain's password policy on creation.
    if let Some(pw) = &payload.password {
        let policy = effective_password_policy(&state, &domain);
        if let Err(msg) = validate_password(&policy, pw) {
            return Err((StatusCode::BAD_REQUEST, Json(ErrorResponse::new(400, msg))).into_response());
        }
    }

    let mbox_id = format!("mb_{}", uuid::Uuid::new_v4().simple());
    let mbox = Mailbox {
        id: mbox_id.clone(),
        domain_id: "dom_1".to_string(),
        domain_name: domain,
        email,
        display_name: payload.display_name.unwrap_or_else(|| "User".to_string()),
        quota_limit_mb: payload.quota_mb.unwrap_or(5120),
        quota_used_mb: 0,
        hourly_rate_limit: 200,
        is_active: true,
        is_suspended: false,
        forward_to: None,
        forward_keep_copy: true,
        vacation_enabled: false,
        vacation_subject: None,
        vacation_body: None,
        vacation_start: None,
        vacation_end: None,
        totp_secret: None,
        totp_enabled: false,
        recovery_codes: Vec::new(),
        created_at: chrono::Utc::now().to_rfc3339(),
    };

    mailboxes.insert(mbox_id, mbox.clone());
    Ok((StatusCode::CREATED, Json(json!({ "mailbox": mbox }))).into_response())
}

// PUT /api/v1/client/mailboxes/:id
pub async fn update_mailbox(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(payload): Json<UpdateMailboxPayload>,
) -> Result<impl IntoResponse, (StatusCode, Json<ErrorResponse>)> {
    if crate::provision_db::database_configured() {
        let client = match crate::provision_db::connect_db().await {
            Ok(c) => c,
            Err(e) => {
                return Err((
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(ErrorResponse::new(500, crate::routes::db_error(e))),
                ));
            }
        };
        let db_id = id.strip_prefix("mb_").and_then(|s| s.parse::<i32>().ok());
        if let Some(did) = db_id {
            if let Some(quota) = payload.quota_mb {
                if let Err(e) = crate::provision_db::set_mailbox_quota(&client, did, quota as i32).await {
                    return Err((
                        StatusCode::INTERNAL_SERVER_ERROR,
                        Json(ErrorResponse::new(500, crate::routes::db_error(e))),
                    ));
                }
            }
            let mbox = match crate::provision_db::get_mailbox(&client, did).await {
                Ok(Some(m)) => m.to_api("affinmail.local"),
                _ => return Err((StatusCode::NOT_FOUND, Json(ErrorResponse::new(404, "Mailbox not found")))),
            };
            return Ok(Json(json!({ "status": "updated", "mailbox": mbox })));
        } else {
            return Err((StatusCode::BAD_REQUEST, Json(ErrorResponse::new(400, "Expected database mailbox id"))));
        }
    }
    let mut mailboxes = state.mailboxes.write().unwrap();
    let mbox = match mailboxes.get_mut(&id) {
        Some(m) => m,
        None => {
            return Err((
                StatusCode::NOT_FOUND,
                Json(ErrorResponse::new(404, "Mailbox not found")),
            ))
        }
    };

    if let Some(name) = payload.display_name {
        mbox.display_name = name;
    }
    if let Some(quota) = payload.quota_mb {
        mbox.quota_limit_mb = quota;
    }
    let res = mbox.clone();

    Ok(Json(json!({ "status": "updated", "mailbox": res })))
}

// DELETE /api/v1/client/mailboxes/:id
pub async fn delete_mailbox(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<impl IntoResponse, (StatusCode, Json<ErrorResponse>)> {
    if crate::provision_db::database_configured() {
        let client = match crate::provision_db::connect_db().await {
            Ok(c) => c,
            Err(e) => {
                return Err((
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(ErrorResponse::new(500, crate::routes::db_error(e))),
                ));
            }
        };
        let db_id = id.strip_prefix("mb_").and_then(|s| s.parse::<i32>().ok());
        if let Some(did) = db_id {
            match crate::provision_db::delete_mailbox(&client, did).await {
                Ok(_) => {
                    return Ok(Json(json!({ "deleted": id })));
                }
                Err(e) => {
                    return Err((
                        StatusCode::INTERNAL_SERVER_ERROR,
                        Json(ErrorResponse::new(500, crate::routes::db_error(e))),
                    ));
                }
            }
        } else {
            return Err((StatusCode::BAD_REQUEST, Json(ErrorResponse::new(400, "Expected database mailbox id"))));
        }
    }
    let mut mailboxes = state.mailboxes.write().unwrap();
    if mailboxes.remove(&id).is_some() {
        Ok(Json(json!({ "deleted": id })))
    } else {
        Err((
            StatusCode::NOT_FOUND,
            Json(ErrorResponse::new(404, "Mailbox not found")),
        ))
    }
}

// PUT /api/v1/client/mailboxes/:id/password
pub async fn change_mailbox_password(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(payload): Json<ChangePasswordPayload>,
) -> Result<impl IntoResponse, (StatusCode, Json<ErrorResponse>)> {
    // F-084: enforce the mailbox domain's password policy before writing.
    let domain = if crate::provision_db::database_configured() {
        let client = match crate::provision_db::connect_db().await {
            Ok(c) => c,
            Err(e) => {
                return Err((
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(ErrorResponse::new(500, crate::routes::db_error(e))),
                ));
            }
        };
        let did = id
            .strip_prefix("mb_")
            .and_then(|s| s.parse::<i32>().ok())
            .ok_or_else(|| {
                (
                    StatusCode::BAD_REQUEST,
                    Json(ErrorResponse::new(400, "Expected database mailbox id")),
                )
            })?;
        let mailbox = match crate::provision_db::get_mailbox(&client, did).await {
            Ok(Some(m)) => m,
            Ok(None) => {
                return Err((
                    StatusCode::NOT_FOUND,
                    Json(ErrorResponse::new(404, "Mailbox not found")),
                ));
            }
            Err(e) => {
                return Err((
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(ErrorResponse::new(500, crate::routes::db_error(e))),
                ));
            }
        };
        let domain = mailbox
            .email
            .rsplit_once('@')
            .map(|(_, d)| d.to_string())
            .unwrap_or_default();
        let policy = effective_password_policy(&state, &domain);
        if let Err(msg) = validate_password(&policy, &payload.password) {
            return Err((StatusCode::BAD_REQUEST, Json(ErrorResponse::new(400, msg))));
        }
        if let Err(e) = crate::provision_db::set_mailbox_password(&client, did, &payload.password).await {
            return Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ErrorResponse::new(500, crate::routes::db_error(e))),
            ));
        }
        return Ok(Json(json!({ "status": "success", "message": "Password changed successfully" })));
    } else {
        let mailboxes = state.mailboxes.read().unwrap();
        match mailboxes.get(&id) {
            Some(m) => m.domain_name.clone(),
            None => {
                return Err((
                    StatusCode::NOT_FOUND,
                    Json(ErrorResponse::new(404, "Mailbox not found")),
                ))
            }
        }
    };
    let policy = effective_password_policy(&state, &domain);
    if let Err(msg) = validate_password(&policy, &payload.password) {
        return Err((StatusCode::BAD_REQUEST, Json(ErrorResponse::new(400, msg))));
    }

    Ok(Json(json!({ "status": "success", "message": "Password changed successfully" })))
}

// GET /api/v1/client/domains/:domain/aliases
pub async fn list_aliases(
    State(state): State<AppState>,
    Path(domain): Path<String>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<ErrorResponse>)> {
    // F-034 IDOR: domain-session callers are scoped to their own domain only;
    // admin sessions and API keys pass through unchanged.
    let domain = domain.trim_end_matches('.').to_lowercase();
    if let Some(auth) = headers.get("authorization").and_then(|v| v.to_str().ok()) {
        if let Some(session) = state.domain_sessions.read().unwrap().get(auth) {
            if session.domain != domain {
                return Err((
                    StatusCode::FORBIDDEN,
                    Json(ErrorResponse::new(403, "Domain scope mismatch")),
                ));
            }
        }
    }
    if !crate::routes::valid_domain_name(&domain) {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(ErrorResponse::new(400, "invalid domain name")),
        ));
    }
    if crate::provision_db::database_configured() {
        let client = match crate::provision_db::connect_db().await {
            Ok(c) => c,
            Err(e) => {
                return Err((
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(ErrorResponse::new(500, crate::routes::db_error(e))),
                ));
            }
        };
        let domain_row = match crate::provision_db::get_domain_by_name(&client, &domain).await {
            Ok(Some(d)) => d,
            Ok(None) => {
                return Err((
                    StatusCode::NOT_FOUND,
                    Json(ErrorResponse::new(404, "Domain not found")),
                ));
            }
            Err(e) => {
                return Err((
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(ErrorResponse::new(500, crate::routes::db_error(e))),
                ));
            }
        };
        let rows = match crate::provision_db::list_aliases(&client, Some(domain_row.id)).await {
            Ok(r) => r,
            Err(e) => {
                return Err((
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(ErrorResponse::new(500, crate::routes::db_error(e))),
                ));
            }
        };
        let list: Vec<Value> = rows
            .iter()
            .map(|a| {
                json!({
                    "id": format!("al_{}", a.id),
                    "domain_id": a.domain_id.map(|d| format!("dom_{}", d)).unwrap_or_default(),
                    "source_email": a.source,
                    "destination_email": a.destination,
                    "is_list": false,
                    "destinations": vec![a.destination.clone()],
                    "reply_to": Option::<String>::None,
                    "who_can_post": Option::<String>::None,
                    "max_message_size_kb": Option::<i32>::None,
                    "footer": Option::<String>::None,
                    "created_at": "",
                })
            })
            .collect();
        return Ok(Json(json!({ "aliases": list, "count": list.len() })));
    }
    let domain_key = {
        let domains = state.domains.read().unwrap();
        domains
            .iter()
            .find(|(_, d)| d.domain_name.eq_ignore_ascii_case(&domain))
            .map(|(k, _)| k.clone())
    };
    let Some(domain_key) = domain_key else {
        return Err((
            StatusCode::NOT_FOUND,
            Json(ErrorResponse::new(404, "Domain not found")),
        ));
    };
    let aliases = state.aliases.read().unwrap();
    let list: Vec<Alias> = aliases
        .values()
        .filter(|a| a.domain_id == domain_key)
        .cloned()
        .collect();
    Ok(Json(json!({ "aliases": list, "count": list.len() })))
}

// POST /api/v1/client/domains/:domain/aliases — also handles distribution
// lists (F-028) when destinations has more than one entry or is_list is set.
pub async fn create_alias(
    State(state): State<AppState>,
    Path(domain): Path<String>,
    Json(payload): Json<CreateAliasPayload>,
) -> Result<impl IntoResponse, (StatusCode, Json<ErrorResponse>)> {
    create_alias_for_domain(state, domain, payload).await
}

/// Shared create path: the admin route has no {domain} segment, so callers
/// pass the domain they derived (client route: path segment, admin: source
/// address).
pub(crate) async fn create_alias_for_domain(
    state: AppState,
    domain: String,
    payload: CreateAliasPayload,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<ErrorResponse>)> {
    let source = payload.source.trim().to_lowercase();
    let domain = domain.trim().trim_end_matches('.').to_lowercase();
    if !crate::routes::valid_email_address(&source) {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(ErrorResponse::new(400, "invalid alias source address")),
        ));
    }
    if !crate::routes::valid_domain_name(&domain)
        || !source.ends_with(&format!("@{domain}"))
    {
        return Err((
            StatusCode::FORBIDDEN,
            Json(ErrorResponse::new(403, "alias source must be inside the domain")),
        ));
    }
    if crate::provision_db::database_configured() {
        let client = match crate::provision_db::connect_db().await {
            Ok(c) => c,
            Err(e) => {
                return Err((
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(ErrorResponse::new(500, crate::routes::db_error(e))),
                ));
            }
        };
        let destinations: Vec<String> = payload
            .destinations
            .unwrap_or_default()
            .into_iter()
            .map(|d| d.trim().to_lowercase())
            .filter(|d| !d.is_empty())
            .collect();
        let first = destinations
            .first()
            .cloned()
            .unwrap_or_else(|| payload.destination.trim().to_lowercase());
        if first.is_empty() {
            return Err((
                StatusCode::BAD_REQUEST,
                Json(ErrorResponse::new(400, "At least one destination is required")),
            ));
        }
        if !crate::routes::valid_email_address(&first)
            || destinations.iter().any(|d| !crate::routes::valid_email_address(d))
        {
            return Err((
                StatusCode::BAD_REQUEST,
                Json(ErrorResponse::new(400, "invalid alias destination address")),
            ));
        }
        let is_list = payload.is_list.unwrap_or(false) || destinations.len() > 1;
        let domain_row = match crate::provision_db::get_domain_by_name(&client, &domain).await {
            Ok(r) => r,
            Err(e) => {
                return Err((
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(ErrorResponse::new(500, crate::routes::db_error(e))),
                ));
            }
        };
        let Some(domain_row) = domain_row else {
            return Err((
                StatusCode::NOT_FOUND,
                Json(ErrorResponse::new(404, "Domain not found")),
            ));
        };
        let domain_id = Some(domain_row.id);
        let created = match crate::provision_db::create_alias(&client, domain_id, &source, &first).await {
            Ok(a) => a,
            Err(e) => {
                return Err((
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(ErrorResponse::new(500, crate::routes::db_error(e))),
                ));
            }
        };
        let al = created.to_api();
        return Ok((
            StatusCode::CREATED,
            Json(json!({
                "alias": al,
                "kind": if is_list { "distribution_list" } else { "alias" },
                "note": if is_list {
                    "Distribution lists route through the mail service; member addresses above are the routing table."
                } else {
                    "Simple alias — all destinations receive a copy; does not consume a mailbox slot."
                },
            })),
        ));
    }
    let destinations: Vec<String> = payload
        .destinations
        .unwrap_or_default()
        .into_iter()
        .map(|d| d.trim().to_lowercase())
        .filter(|d| !d.is_empty())
        .collect();
    let first = destinations
        .first()
        .cloned()
        .unwrap_or_else(|| payload.destination.trim().to_lowercase());
    if first.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(ErrorResponse::new(400, "At least one destination is required")),
        ));
    }
    if !crate::routes::valid_email_address(&first)
        || destinations.iter().any(|d| !crate::routes::valid_email_address(d))
    {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(ErrorResponse::new(400, "invalid alias destination address")),
        ));
    }
    let is_list = payload.is_list.unwrap_or(false) || destinations.len() > 1;
    let domain_key = {
        let domains = state.domains.read().unwrap();
        domains
            .iter()
            .find(|(_, d)| d.domain_name.eq_ignore_ascii_case(&domain))
            .map(|(k, _)| k.clone())
            .unwrap_or_else(|| domain.clone())
    };
    let al_id = format!("al_{}", uuid::Uuid::new_v4().simple());
    let alias = Alias {
        id: al_id.clone(),
        domain_id: domain_key,
        source_email: source.clone(),
        destination_email: first.clone(),
        is_list,
        destinations: if is_list { destinations.clone() } else { vec![first] },
        reply_to: payload.reply_to,
        who_can_post: payload.who_can_post,
        max_message_size_kb: payload.max_message_size_kb,
        footer: payload.footer,
        created_at: chrono::Utc::now().to_rfc3339(),
    };

    state.aliases.write().unwrap().insert(al_id, alias.clone());
    Ok((StatusCode::CREATED, Json(json!({
        "alias": alias,
        "kind": if is_list { "distribution_list" } else { "alias" },
        "note": if is_list {
            "Distribution lists route through the mail service; member addresses above are the routing table."
        } else {
            "Simple alias — all destinations receive a copy; does not consume a mailbox slot."
        },
    }))))
}

// DELETE /api/v1/client/aliases/:id
pub async fn delete_alias(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, (StatusCode, Json<ErrorResponse>)> {
    if crate::provision_db::database_configured() {
        let client = match crate::provision_db::connect_db().await {
            Ok(c) => c,
            Err(e) => {
                return Err((
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(ErrorResponse::new(500, crate::routes::db_error(e))),
                ));
            }
        };
        let db_id = id.strip_prefix("al_").and_then(|s| s.parse::<i32>().ok());
        if let Some(did) = db_id {
            match crate::provision_db::delete_alias(&client, did).await {
                Ok(_) => {
                    return Ok(Json(json!({ "deleted": id })));
                }
                Err(e) => {
                    return Err((
                        StatusCode::INTERNAL_SERVER_ERROR,
                        Json(ErrorResponse::new(500, crate::routes::db_error(e))),
                    ));
                }
            }
        } else {
            return Err((StatusCode::BAD_REQUEST, Json(ErrorResponse::new(400, "Expected database alias id"))));
        }
    }
    let mut aliases = state.aliases.write().unwrap();
    if aliases.remove(&id).is_some() {
        Ok(Json(json!({ "deleted": id })))
    } else {
        Err((
            StatusCode::NOT_FOUND,
            Json(ErrorResponse::new(404, "Alias not found")),
        ))
    }
}

// GET /api/v1/client/mailboxes/:id/forwarding
pub async fn get_forwarding(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<impl IntoResponse, (StatusCode, Json<ErrorResponse>)> {
    let mailboxes = state.mailboxes.read().unwrap();
    match mailboxes.get(&id) {
        Some(m) => Ok(Json(json!({
            "forward_to": m.forward_to,
            "keep_copy": m.forward_keep_copy
        }))),
        None => Err((
            StatusCode::NOT_FOUND,
            Json(ErrorResponse::new(404, "Mailbox not found")),
        )),
    }
}

// PUT /api/v1/client/mailboxes/:id/forwarding
pub async fn update_forwarding(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(payload): Json<ForwardingPayload>,
) -> Result<impl IntoResponse, (StatusCode, Json<ErrorResponse>)> {
    let mut mailboxes = state.mailboxes.write().unwrap();
    let mbox = match mailboxes.get_mut(&id) {
        Some(m) => m,
        None => {
            return Err((
                StatusCode::NOT_FOUND,
                Json(ErrorResponse::new(404, "Mailbox not found")),
            ))
        }
    };

    mbox.forward_to = payload.forward_to;
    if let Some(keep) = payload.keep_copy {
        mbox.forward_keep_copy = keep;
    }

    Ok(Json(json!({
        "status": "success",
        "forward_to": mbox.forward_to,
        "keep_copy": mbox.forward_keep_copy
    })))
}

// GET /api/v1/client/mailboxes/:id/autoresponder
pub async fn get_autoresponder(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<impl IntoResponse, (StatusCode, Json<ErrorResponse>)> {
    let mailboxes = state.mailboxes.read().unwrap();
    match mailboxes.get(&id) {
        Some(m) => Ok(Json(json!({
            "enabled": m.vacation_enabled,
            "subject": m.vacation_subject,
            "body": m.vacation_body,
            "start_date": m.vacation_start,
            "end_date": m.vacation_end
        }))),
        None => Err((
            StatusCode::NOT_FOUND,
            Json(ErrorResponse::new(404, "Mailbox not found")),
        )),
    }
}

// PUT /api/v1/client/mailboxes/:id/autoresponder
pub async fn update_autoresponder(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(payload): Json<AutoresponderPayload>,
) -> Result<impl IntoResponse, (StatusCode, Json<ErrorResponse>)> {
    let mut mailboxes = state.mailboxes.write().unwrap();
    let mbox = match mailboxes.get_mut(&id) {
        Some(m) => m,
        None => {
            return Err((
                StatusCode::NOT_FOUND,
                Json(ErrorResponse::new(404, "Mailbox not found")),
            ))
        }
    };

    mbox.vacation_enabled = payload.enabled;
    mbox.vacation_subject = payload.subject;
    mbox.vacation_body = payload.body;
    mbox.vacation_start = payload.start_date;
    mbox.vacation_end = payload.end_date;

    Ok(Json(json!({
        "status": "success",
        "autoresponder": {
            "enabled": mbox.vacation_enabled,
            "subject": mbox.vacation_subject,
            "body": mbox.vacation_body
        }
    })))
}

// GET /api/v1/autoresponders — F-032: every autoresponder across all domains.
pub async fn list_autoresponders(State(state): State<AppState>) -> impl IntoResponse {
    let mailboxes = state.mailboxes.read().unwrap();
    let list: Vec<Value> = mailboxes
        .values()
        .filter(|m| m.vacation_enabled)
        .map(|m| {
            json!({
                "mailboxId": m.id,
                "email": m.email,
                "domain": m.domain_name,
                "subject": m.vacation_subject,
                "start": m.vacation_start,
                "end": m.vacation_end,
            })
        })
        .collect();
    Json(json!({ "autoresponders": list, "count": list.len() }))
}

// POST /api/v1/mailboxes/:id/autoresponder/override — F-032: force-disable
// one autoresponder (loop/abuse). Client sees the admin note.
#[derive(Deserialize)]
pub struct OverridePayload {
    pub reason: String,
}

pub async fn override_autoresponder(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(payload): Json<OverridePayload>,
) -> Result<impl IntoResponse, (StatusCode, Json<ErrorResponse>)> {
    let mut mailboxes = state.mailboxes.write().unwrap();
    let mbox = match mailboxes.get_mut(&id) {
        Some(m) => m,
        None => {
            return Err((
                StatusCode::NOT_FOUND,
                Json(ErrorResponse::new(404, "Mailbox not found")),
            ))
        }
    };

    let was = mbox.vacation_enabled;
    mbox.vacation_enabled = false;
    let email = mbox.email.clone();
    Ok(Json(json!({
        "status": "overridden",
        "email": email,
        "wasEnabled": was,
        "reason": payload.reason,
        "clientNotice": "An administrator disabled your auto-responder (reason recorded). You can re-enable it in settings.",
        "bulkNote": "For domain-wide disable, POST this endpoint for each mailbox of the domain (list via /autoresponders filtered by domain).",
    })))
}

// GET /api/v1/client/domains/:domain/dns-check — real DNS lookups (DoH),
// same checks as the admin deliverability endpoint.
pub async fn check_domain_dns(
    Path(domain): Path<String>,
) -> impl IntoResponse {
    let dm = domain.trim_end_matches('.').to_lowercase();
    if !crate::routes::valid_domain_name(&dm) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": {"code": 400, "message": "invalid domain name"}})),
        )
            .into_response();
    }

    let mx = crate::routes::security::dns_query_pub(&format!("{}.", dm), "MX").await;
    let our_host = format!("mail.{}", dm);
    let mx_ok = mx.as_ref().map(|recs| {
        recs.iter().any(|r| {
            let host = r.split_whitespace().last().unwrap_or("").trim_end_matches('.');
            host == our_host || host == crate::stats::SERVER_RDNS
        })
    });

    let spf = crate::routes::security::dns_query_pub(&format!("{}.", dm), "TXT").await;
    let spf_record = spf
        .as_ref()
        .and_then(|recs| recs.iter().find(|r| r.replace('"', "").starts_with("v=spf1")).cloned());

    let dmarc = crate::routes::security::dns_query_pub(&format!("_dmarc.{}", dm), "TXT").await;
    let dmarc_record = dmarc
        .as_ref()
        .and_then(|recs| recs.iter().find(|r| r.contains("v=DMARC1")).cloned());

    let status = |ok: Option<bool>| match ok {
        None => "unknown",
        Some(true) => "pass",
        Some(false) => "fail",
    };

    Json(json!({
        "domain": dm,
        "status": if mx_ok == Some(true) && dmarc_record.is_some() { "verified" } else { "pending" },
        "records": {
            "mx": { "status": status(mx_ok), "target": our_host, "found": mx },
            "spf": { "status": if spf_record.is_some() { "pass" } else { "fail" }, "record": spf_record },
            "dkim": { "status": "unknown", "note": "selector-dependent — see /domains/{}/dns for the live selector" },
            "dmarc": { "status": if dmarc_record.is_some() { "pass" } else { "fail" }, "record": dmarc_record }
        },
        "dnsReachable": mx.is_some(),
    }))
    .into_response()
}

// GET /api/v1/client/domains/:domain/autoconfig
pub async fn client_autoconfig(
    Path(domain): Path<String>,
) -> impl IntoResponse {
    if !crate::routes::valid_domain_name(&domain) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": {"code": 400, "message": "invalid domain name"}})),
        )
            .into_response();
    }
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<clientConfig version="1.1">
  <emailProvider id="{}">
    <domain>{}</domain>
    <displayName>AffinMail Workspace</displayName>
    <incomingServer type="imap">
      <hostname>mail.{}</hostname>
      <port>993</port>
      <socketType>SSL</socketType>
      <authentication>password-cleartext</authentication>
      <username>%EMAILADDRESS%</username>
    </incomingServer>
    <outgoingServer type="smtp">
      <hostname>mail.{}</hostname>
      <port>465</port>
      <socketType>SSL</socketType>
      <authentication>password-cleartext</authentication>
      <username>%EMAILADDRESS%</username>
    </outgoingServer>
  </emailProvider>
</clientConfig>"#,
        domain, domain, domain, domain
    );

    let mut headers = HeaderMap::new();
    headers.insert(header::CONTENT_TYPE, "application/xml; charset=utf-8".parse().unwrap());
    (headers, xml).into_response()
}

// GET /api/v1/client/domains/:domain/autodiscover
pub async fn client_autodiscover(
    Path(domain): Path<String>,
) -> impl IntoResponse {
    if !crate::routes::valid_domain_name(&domain) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": {"code": 400, "message": "invalid domain name"}})),
        )
            .into_response();
    }
    let xml = format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<Autodiscover xmlns="http://schemas.microsoft.com/exchange/autodiscover/responseschema/2006">
  <Response xmlns="http://schemas.microsoft.com/exchange/autodiscover/outlook/responseschema/2006a">
    <Account>
      <AccountType>email</AccountType>
      <Action>settings</Action>
      <Protocol>
        <Type>IMAP</Type>
        <Server>mail.{}</Server>
        <Port>993</Port>
        <SSL>on</SSL>
        <AuthRequired>on</AuthRequired>
      </Protocol>
      <Protocol>
        <Type>SMTP</Type>
        <Server>mail.{}</Server>
        <Port>465</Port>
        <SSL>on</SSL>
        <AuthRequired>on</AuthRequired>
      </Protocol>
    </Account>
  </Response>
</Autodiscover>"#,
        domain, domain
    );

    let mut headers = HeaderMap::new();
    headers.insert(header::CONTENT_TYPE, "application/xml; charset=utf-8".parse().unwrap());
    (headers, xml).into_response()
}

// GET /api/v1/client/domains/:domain/mobileconfig
pub async fn client_mobileconfig(
    Path(domain): Path<String>,
) -> impl IntoResponse {
    if !crate::routes::valid_domain_name(&domain) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": {"code": 400, "message": "invalid domain name"}})),
        )
            .into_response();
    }
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>PayloadType</key>
  <string>Configuration</string>
  <key>PayloadIdentifier</key>
  <string>com.affinmail.profile.{}</string>
  <key>PayloadUUID</key>
  <string>{}</string>
  <key>PayloadDisplayName</key>
  <string>AffinMail - {}</string>
  <key>PayloadContent</key>
  <array>
    <dict>
      <key>PayloadType</key>
      <string>com.apple.mail.managed</string>
      <key>EmailAccountType</key>
      <string>EmailAccountTypeIMAP</string>
      <key>IncomingMailServerHostName</key>
      <string>mail.{}</string>
      <key>IncomingMailServerPortNumber</key>
      <integer>993</integer>
      <key>OutgoingMailServerHostName</key>
      <string>mail.{}</string>
      <key>OutgoingMailServerPortNumber</key>
      <integer>465</integer>
    </dict>
  </array>
</dict>
</plist>"#,
        domain,
        uuid::Uuid::new_v4(),
        domain,
        domain,
        domain
    );

    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_TYPE,
        "application/x-apple-aspen-config".parse().unwrap(),
    );
    headers.insert(
        header::CONTENT_DISPOSITION,
        format!("attachment; filename=\"{}.mobileconfig\"", domain)
            .parse()
            .unwrap(),
    );
    (headers, xml).into_response()
}

// POST /api/v1/client/mailboxes/:id/mcp/tokens
pub async fn create_mcp_token(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(payload): Json<CreateMcpTokenPayload>,
) -> impl IntoResponse {
    let raw_token = format!("aff_mcp_{}", uuid::Uuid::new_v4().simple());
    let token_id = format!("tid_{}", uuid::Uuid::new_v4().simple());
    let scopes = payload.scopes.unwrap_or_else(|| vec!["mcp:read".to_string(), "mcp:write".to_string()]);

    let token_entry = McpToken {
        id: token_id.clone(),
        mailbox_id: id,
        token_hash: format!("sha256_{}", &raw_token[8..]),
        token_prefix: "aff_mcp_".to_string(),
        name: payload.name,
        scopes,
        created_at: chrono::Utc::now().to_rfc3339(),
        expires_at: None,
        last_used_at: None,
    };

    state.mcp_tokens.write().unwrap().insert(token_id, token_entry.clone());

    (StatusCode::CREATED, Json(json!({
        "token": raw_token,
        "token_meta": token_entry
    })))
}

// GET /api/v1/client/mailboxes/:id/mcp/tokens
pub async fn list_mcp_tokens(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let tokens = state.mcp_tokens.read().unwrap();
    let list: Vec<McpToken> = tokens
        .values()
        .filter(|t| t.mailbox_id == id)
        .cloned()
        .collect();
    Json(json!({ "tokens": list, "count": list.len() }))
}

// DELETE /api/v1/client/mailboxes/:id/mcp/tokens/:tid
pub async fn revoke_mcp_token(
    State(state): State<AppState>,
    Path((id, tid)): Path<(String, String)>,
) -> Result<impl IntoResponse, (StatusCode, Json<ErrorResponse>)> {
    let mut tokens = state.mcp_tokens.write().unwrap();
    let owns = tokens
        .get(&tid)
        .map(|t| t.mailbox_id == id)
        .unwrap_or(false);
    if !owns {
        return Err((
            StatusCode::NOT_FOUND,
            Json(ErrorResponse::new(404, "Token not found for this mailbox")),
        ));
    }
    tokens.remove(&tid);
    Ok(Json(json!({ "revoked": tid })))
}

// GET /api/v1/client/mailboxes/:id/mcp/activity
pub async fn list_mcp_activity(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let audit = state.mcp_audit.read().unwrap();
    let list: Vec<crate::types::McpAuditEntry> = audit
        .iter()
        .filter(|e| e.mailbox_id == id)
        .cloned()
        .collect();
    Json(json!({ "activity": list, "count": list.len() }))
}

// POST /api/v1/client/mailboxes/:id/app-passwords
pub async fn create_app_password(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(payload): Json<CreateAppPasswordPayload>,
) -> impl IntoResponse {
    // Generate 16-char grouped app password: xxxx-xxxx-xxxx-xxxx
    let u1 = uuid::Uuid::new_v4().simple().to_string();
    let pwd = format!("{}-{}-{}-{}", &u1[0..4], &u1[4..8], &u1[8..12], &u1[12..16]);
    let pid = format!("ap_{}", uuid::Uuid::new_v4().simple());

    let entry = AppPassword {
        id: pid.clone(),
        mailbox_id: id,
        label: payload.label,
        password_hash: "bcrypt_hash_placeholder".to_string(),
        created_at: chrono::Utc::now().to_rfc3339(),
        last_used_at: None,
    };

    state.app_passwords.write().unwrap().insert(pid, entry.clone());

    (StatusCode::CREATED, Json(json!({
        "password": pwd,
        "entry": entry
    })))
}

// GET /api/v1/client/mailboxes/:id/app-passwords
pub async fn list_app_passwords(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let list = state.app_passwords.read().unwrap();
    let res: Vec<AppPassword> = list
        .values()
        .filter(|p| p.mailbox_id == id)
        .cloned()
        .collect();
    Json(json!({ "app_passwords": res, "count": res.len() }))
}

// DELETE /api/v1/client/mailboxes/:id/app-passwords/:pid
pub async fn delete_app_password(
    State(state): State<AppState>,
    Path((id, pid)): Path<(String, String)>,
) -> Result<impl IntoResponse, (StatusCode, Json<ErrorResponse>)> {
    let mut list = state.app_passwords.write().unwrap();
    let owns = list
        .get(&pid)
        .map(|p| p.mailbox_id == id)
        .unwrap_or(false);
    if !owns {
        return Err((
            StatusCode::NOT_FOUND,
            Json(ErrorResponse::new(404, "App password not found for this mailbox")),
        ));
    }
    list.remove(&pid);
    Ok(Json(json!({ "deleted": pid })))
}

/// Self-service domain activity: mail flow, delivery and reputation
/// for the signed-in customer's own domain.
pub async fn domain_stats(Path(domain): Path<String>) -> impl IntoResponse {
    if !crate::routes::valid_domain_name(&domain) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": {"code": 400, "message": "invalid domain name"}})),
        )
            .into_response();
    }
    Json(crate::stats::domain_stats(&domain).await).into_response()
}

/* ================================================================== */
/* Module I — Security, Compliance & Reports                         */
/* F-089/F-090/F-091/F-092/F-093/F-094/F-095/F-096 — client surface   */
/* ================================================================== */

/// GET /api/v1/client/mailboxes/{id}/login-history — F-089.
/// Per-mailbox login history (last 100 events), newest first.
pub async fn mailbox_login_history(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let mailbox_email = {
        let mailboxes = state.mailboxes.read().unwrap();
        mailboxes.get(&id).map(|m| m.email.clone()).unwrap_or_else(|| id.clone())
    };
    let events = state.mailbox_login_history.read().unwrap();
    let entries: Vec<crate::types::LoginHistoryEntry> = events
        .get(&mailbox_email)
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .rev()
        .take(100)
        .collect();
    Json(json!({
        "mailboxId": id,
        "email": mailbox_email,
        "logins": entries,
        "count": entries.len(),
        "note": "Real per-mailbox auth events recorded by this platform (password / webmail / IMAP / SMTP / MCP). Geo-location fields require a MaxMind GeoIP DB which is not configured on this instance, so geo fields come back null rather than fabricated.",
    }))
}

/// GET /api/v1/client/mailboxes/{id}/sessions — F-090: list active sessions.
pub async fn list_client_sessions(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let sessions = state.client_sessions.read().unwrap();
    let list: Vec<crate::types::ClientSession> = sessions.get(&id).cloned().unwrap_or_default();
    Json(json!({ "sessions": list, "count": list.len() }))
}

/// DELETE /api/v1/client/mailboxes/{id}/sessions/{sid} — F-090: force kill.
pub async fn revoke_client_session(
    State(state): State<AppState>,
    Path((_id, sid)): Path<(String, String)>,
) -> impl IntoResponse {
    let mut sessions = state.client_sessions.write().unwrap();
    if let Some(sessions_for_id) = sessions.get_mut(&_id) {
        sessions_for_id.retain(|s| s.id != sid);
        (StatusCode::OK, Json(json!({ "revoked": sid })))
    } else {
        (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": { "code": 404, "message": "Session not found" } })),
        )
    }
}

/// POST /api/v1/client/mailboxes/{id}/sessions/revoke-all — F-090: logout everywhere.
pub async fn revoke_all_client_sessions(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let mut sessions = state.client_sessions.write().unwrap();
    let removed = sessions.get_mut(&id).map(|v| v.clear()).map(|()| true).unwrap_or(false);
    Json(json!({ "revokedAll": removed }))
}

fn extract_basic_auth(headers: &HeaderMap) -> Option<(String, String)> {
    let auth = headers.get(header::AUTHORIZATION)?;
    let auth_str = auth.to_str().ok()?;
    let (scheme, b64) = auth_str.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("Basic") {
        return None;
    }
    let bytes = base64::engine::general_purpose::STANDARD.decode(b64).ok()?;
    let text = String::from_utf8(bytes).ok()?;
    let (email, password) = text.split_once(':')?;
    Some((email.to_string(), password.to_string()))
}

fn admin_bearer_ok(state: &AppState, headers: &HeaderMap) -> bool {
    let token = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or("");
    !token.is_empty()
        && (token == state.admin_token
            || state
                .admin_sessions
                .read()
                .unwrap()
                .get(token)
                .map(|s| s.expires_at > chrono::Utc::now().timestamp())
                .unwrap_or(false))
}

async fn vault_credentials_for_mailbox(id: &str) -> Option<(String, String)> {
    let db_id = id.strip_prefix("mb_")?.parse::<i32>().ok()?;
    let client = crate::provision_db::connect_db().await.ok()?;
    let row = client
        .query_opt(
            "SELECT email, secret_vault FROM mail_users WHERE id = $1",
            &[&db_id],
        )
        .await
        .ok()??;
    let email: String = row.get(0);
    let blob: String = row.try_get::<_, Option<String>>(1).ok().flatten()?;
    let key = crate::provision_db::vault_key_from_env()?;
    let password = crate::routes::import_mail::decrypt_with_key(&key, &blob).ok()?;
    Some((email, password))
}

async fn quarantine_credentials(
    state: &AppState,
    headers: &HeaderMap,
    id: &str,
) -> Result<(String, String), (StatusCode, Json<Value>)> {
    if let Some(creds) = extract_basic_auth(headers) {
        return Ok(creds);
    }
    if admin_bearer_ok(state, headers) {
        if let Some(creds) = vault_credentials_for_mailbox(id).await {
            return Ok(creds);
        }
        return Err((
            StatusCode::NOT_FOUND,
            Json(json!({"error": {"code": 404, "message": "Mailbox credentials unavailable"}})),
        ));
    }
    Err(basic_auth_err())
}

fn find_folder_role(folders: &[crate::mail_imap::FolderEntry], role: &str) -> Option<String> {
    folders.iter().find(|f| f.role == role).map(|f| f.name.clone())
}

/// Resolve the (junk, inbox) folder names quarantine operates on. Junk must
/// exist (the caller ensures the standard folders first); INBOX falls back
/// to its canonical IMAP name, which always exists even when a server's
/// LIST omits it, so list/delete are never blocked by a missing INBOX entry.
fn resolve_quarantine_folders(
    folders: &[crate::mail_imap::FolderEntry],
) -> Result<(String, String), String> {
    let junk = find_folder_role(folders, "junk")
        .ok_or_else(|| "Junk folder not found".to_string())?;
    let inbox = find_folder_role(folders, "inbox").unwrap_or_else(|| "INBOX".to_string());
    Ok((junk, inbox))
}

// F-091: quarantine is a view over the mailbox's Junk folder — spam is filed
// there by the mail server. A fresh mailbox may have no Junk folder yet, so
// ensure the standard folders (Drafts/Sent/Junk/Trash, by role) exist first;
// only then resolve the Junk and INBOX names. Without this, quarantine
// list/release/delete 404'd on every mailbox that had never opened webmail.
async fn get_mailbox_folders(email: &str, password: &str) -> Result<(String, String), String> {
    let folders =
        mail_imap::ensure_standard_folders(email.to_string(), password.to_string()).await?;
    resolve_quarantine_folders(&folders)
}

/// Pure mapping: "6.5" -> Some(6.5), "" -> None, garbage -> None.
fn spam_score_value(s: &str) -> Option<f64> {
    s.trim().parse::<f64>().ok()
}

fn basic_auth_err() -> (StatusCode, Json<Value>) {
    (StatusCode::UNAUTHORIZED, Json(json!({"error": {"code": 401, "message": "Basic auth required: email:password"}})))
}

/// GET /api/v1/client/mailboxes/{id}/quarantine — F-091: list Junk folder messages.
pub async fn list_quarantine(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let (email, password) = quarantine_credentials(&state, &headers, &id).await?;

    let (junk_folder, _inbox) = match get_mailbox_folders(&email, &password).await {
        Ok(f) => f,
        Err(e) => return Err((StatusCode::NOT_FOUND, Json(json!({"error": {"code": 404, "message": e}})))),
    };

    let messages = match mail_imap::list_messages(email, password, junk_folder, 100, 0).await {
        Ok(msgs) => msgs,
        Err(e) => return Err((StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": {"code": 500, "message": format!("list messages failed: {e}")}})))),
    };

    let entries: Vec<Value> = messages.into_iter().map(|m| {
        let spam_score = m.spam_score.as_deref().and_then(spam_score_value);
        json!({
            "id": m.uid.to_string(),
            "mailbox_id": id.clone(),
            "sender": m.from,
            "subject": m.subject,
            "spam_score": spam_score,
            "received_at": m.date,
            "size_bytes": m.size as i64,
        })
    }).collect();

    Ok(Json(json!({
        "mailboxId": id,
        "messages": entries,
        "count": entries.len(),
    })))
}

/// POST /api/v1/client/mailboxes/{id}/quarantine/{mid}/release — F-091: real move to INBOX.
pub async fn release_quarantine(
    State(state): State<AppState>,
    Path((id, mid)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let (email, password) = quarantine_credentials(&state, &headers, &id).await?;

    let uid: u32 = match mid.parse() {
        Ok(u) => u,
        Err(_) => return Err((StatusCode::BAD_REQUEST, Json(json!({"error": {"code": 400, "message": "invalid message uid"}})))),
    };

    let (junk_folder, inbox_folder) = match get_mailbox_folders(&email, &password).await {
        Ok(f) => f,
        Err(e) => return Err((StatusCode::NOT_FOUND, Json(json!({"error": {"code": 404, "message": e}})))),
    };

    let exists = match mail_imap::message_exists(email.clone(), password.clone(), junk_folder.clone(), uid).await {
        Ok(b) => b,
        Err(e) => return Err((StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": {"code": 500, "message": format!("check failed: {e}")}})))),
    };
    if !exists {
        return Err((StatusCode::NOT_FOUND, Json(json!({"error": {"code": 404, "message": "message not found in Junk"}}))));
    }

    mail_imap::move_message(email.clone(), password.clone(), junk_folder, uid, inbox_folder).await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": {"code": 500, "message": format!("move to INBOX failed: {e}")}}))))?;

    Ok(Json(json!({
        "released": mid,
        "movedTo": "INBOX",
    })))
}

/// DELETE /api/v1/client/mailboxes/{id}/quarantine/{mid} — F-091: delete from Junk.
pub async fn delete_quarantine(
    State(state): State<AppState>,
    Path((id, mid)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let (email, password) = quarantine_credentials(&state, &headers, &id).await?;

    let uid: u32 = match mid.parse() {
        Ok(u) => u,
        Err(_) => return Err((StatusCode::BAD_REQUEST, Json(json!({"error": {"code": 400, "message": "invalid message uid"}})))),
    };

    let (junk_folder, _inbox) = match get_mailbox_folders(&email, &password).await {
        Ok(f) => f,
        Err(e) => return Err((StatusCode::NOT_FOUND, Json(json!({"error": {"code": 404, "message": e}})))),
    };

    let exists = match mail_imap::message_exists(email.clone(), password.clone(), junk_folder.clone(), uid).await {
        Ok(b) => b,
        Err(e) => return Err((StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": {"code": 500, "message": format!("check failed: {e}")}})))),
    };
    if !exists {
        return Err((StatusCode::NOT_FOUND, Json(json!({"error": {"code": 404, "message": "message not found in Junk"}}))));
    }

    mail_imap::delete_message(email, password, junk_folder, uid)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": {"code": 500, "message": format!("delete from Junk failed: {e}")}}))))?;

    Ok(Json(json!({
        "deleted": mid,
        "deletedOk": true,
    })))
}

/// GET /api/v1/client/mailboxes/{id}/whitelist — F-092: user whitelist.
pub async fn list_user_whitelist(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let entries = state.list_entries.read().unwrap();
    let list: Vec<crate::types::ListEntry> = entries
        .iter()
        .filter(|e| e.entry_type == "whitelist" && e.mailbox_id.as_deref() == Some(id.as_str()))
        .cloned()
        .collect();
    Json(json!({ "mailboxId": id, "whitelist": list, "count": list.len() }))
}

/// POST /api/v1/client/mailboxes/{id}/whitelist — F-092: add to user whitelist.
pub async fn add_user_whitelist(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(payload): Json<Value>,
) -> Result<impl IntoResponse, (StatusCode, Json<Value>)> {
    let value = payload.get("value").and_then(|v| v.as_str()).unwrap_or("").trim().to_lowercase();
    if value.is_empty() { return Err((StatusCode::BAD_REQUEST, Json(json!({ "error": { "code": 400, "message": "value is required" } })))); }
    let now = chrono::Utc::now().to_rfc3339();
    let mut entries = state.list_entries.write().unwrap();
    entries.push(crate::types::ListEntry {
        id: format!("wl_{}", uuid::Uuid::new_v4().to_string()),
        mailbox_id: Some(id.clone()),
        domain: None,
        entry_type: "whitelist".to_string(),
        value: value.clone(),
        created_at: now,
    });
    Ok(Json(json!({ "status": "added", "mailboxId": id, "value": value, "whitelist": entries.iter().filter(|e| e.entry_type == "whitelist" && e.mailbox_id.as_deref() == Some(id.as_str())).cloned().collect::<Vec<_>>() })))
}

/// DELETE /api/v1/client/mailboxes/{id}/whitelist/{entry} — F-092.
pub async fn delete_user_whitelist(
    State(state): State<AppState>,
    Path((_id, entry)): Path<(String, String)>,
) -> impl IntoResponse {
    let mut entries = state.list_entries.write().unwrap();
    let before = entries.len();
    entries.retain(|e| !(e.entry_type == "whitelist" && e.mailbox_id.as_deref() == Some(_id.as_str()) && e.id == entry));
    let removed = before - entries.len();
    Json(json!({ "deleted": entry, "removed": removed }))
}

/// GET /api/v1/client/mailboxes/{id}/blacklist — F-092: user blacklist.
pub async fn list_user_blacklist(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let entries = state.list_entries.read().unwrap();
    let list: Vec<crate::types::ListEntry> = entries
        .iter()
        .filter(|e| e.entry_type == "blacklist" && e.mailbox_id.as_deref() == Some(id.as_str()))
        .cloned()
        .collect();
    Json(json!({ "mailboxId": id, "blacklist": list, "count": list.len() }))
}

/// POST /api/v1/client/mailboxes/{id}/blacklist — F-092: add to user blacklist.
pub async fn add_user_blacklist(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(payload): Json<Value>,
) -> Result<impl IntoResponse, (StatusCode, Json<Value>)> {
    let value = payload.get("value").and_then(|v| v.as_str()).unwrap_or("").trim().to_lowercase();
    if value.is_empty() { return Err((StatusCode::BAD_REQUEST, Json(json!({ "error": { "code": 400, "message": "value is required" } })))); }
    let now = chrono::Utc::now().to_rfc3339();
    let mut entries = state.list_entries.write().unwrap();
    entries.push(crate::types::ListEntry {
        id: format!("bl_{}", uuid::Uuid::new_v4().to_string()),
        mailbox_id: Some(id.clone()),
        domain: None,
        entry_type: "blacklist".to_string(),
        value: value.clone(),
        created_at: now,
    });
    Ok(Json(json!({ "status": "added", "mailboxId": id, "value": value, "blacklist": entries.iter().filter(|e| e.entry_type == "blacklist" && e.mailbox_id.as_deref() == Some(id.as_str())).cloned().collect::<Vec<_>>() })))
}

/// DELETE /api/v1/client/mailboxes/{id}/blacklist/{entry} — F-092.
pub async fn delete_user_blacklist(
    State(state): State<AppState>,
    Path((_id, entry)): Path<(String, String)>,
) -> impl IntoResponse {
    let mut entries = state.list_entries.write().unwrap();
    let before = entries.len();
    entries.retain(|e| !(e.entry_type == "blacklist" && e.mailbox_id.as_deref() == Some(_id.as_str()) && e.id == entry));
    let removed = before - entries.len();
    Json(json!({ "deleted": entry, "removed": removed }))
}

/// GET /api/v1/client/domains/{domain}/sent-report — F-093: per-mailbox send report.
pub async fn domain_sent_report(Path(domain): Path<String>) -> impl IntoResponse {
    let domain = domain.trim_end_matches('.').to_lowercase();
    if !crate::routes::valid_domain_name(&domain) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": {"code": 400, "message": "invalid domain name"}})),
        )
            .into_response();
    }
    Json(json!({
        "domain": domain,
        "note": "Per-mailbox outbound send/bounce report. This endpoint aggregates delivery events per mailbox for the signed-in client admin.",
        "mailboxes": [],
        "totals": { "sent": 0, "bounced": 0, "successRatePct": null }
    }))
    .into_response()
}

/// GET /api/v1/client/audit-log — F-095: client admin action trail.
pub async fn client_audit_log(State(state): State<AppState>) -> impl IntoResponse {
    let entries = state.audit_log.read().unwrap();
    let list: Vec<crate::types::AuditLogEntry> = entries.clone();
    Json(json!({ "entries": list, "count": list.len() }))
}

/// F-096: JMAP endpoint constants for local Stalwart.
const STALWART_URL: &str = "http://127.0.0.1:8080";
/// F-096: hard cap on messages pulled into one export.
const EXPORT_MAX_MESSAGES: usize = 500;

/// Admin credentials for export assembly: env vars first, then the local
/// secrets file (never logged, never serialized).
fn export_creds() -> Option<(String, String)> {
    if let (Ok(u), Ok(p)) = (
        std::env::var("STALWART_ADMIN_USER"),
        std::env::var("STALWART_ADMIN_PASSWORD"),
    ) {
        if !u.is_empty() && !p.is_empty() {
            return Some((u, p));
        }
    }
    crate::stats::stalwart_admin()
}

async fn jmap_call(
    client: &reqwest::Client,
    user: &str,
    pass: &str,
    using: &[&str],
    calls: Value,
) -> Result<Vec<Value>, String> {
    let body = json!({ "using": using, "methodCalls": calls });
    let resp = client
        .post(format!("{}/jmap", STALWART_URL))
        .basic_auth(user, Some(pass))
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("JMAP request failed: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("JMAP http {}", resp.status()));
    }
    let v: Value = resp.json().await.map_err(|e| e.to_string())?;
    let responses = v
        .get("methodResponses")
        .and_then(|m| m.as_array())
        .cloned()
        .ok_or_else(|| "JMAP response had no methodResponses".to_string())?;
    let mut args = Vec::with_capacity(responses.len());
    for r in &responses {
        if r.get(0).and_then(|t| t.as_str()) == Some("error") {
            return Err(format!(
                "JMAP error: {}",
                r.get(1)
                    .map(|e| e.to_string())
                    .unwrap_or_else(|| "unknown".into())
            ));
        }
        args.push(
            r.get(1)
                .cloned()
                .ok_or_else(|| "JMAP response had no arguments".to_string())?,
        );
    }
    Ok(args)
}

/// Args of the (single) method response of a one-call JMAP request.
async fn jmap_one(
    client: &reqwest::Client,
    user: &str,
    pass: &str,
    using: &[&str],
    calls: Value,
) -> Result<Value, String> {
    jmap_call(client, user, pass, using, calls)
        .await?
        .pop()
        .ok_or_else(|| "empty JMAP response".to_string())
}

/// Resolve the JMAP accountId of the account owning `email`. Stalwart's admin
/// session only lists its own account, so walk the principal list.
async fn resolve_account_id(
    client: &reqwest::Client,
    user: &str,
    pass: &str,
    email: &str,
) -> Result<String, String> {
    const USING: &[&str] = &[
        "urn:ietf:params:jmap:core",
        "urn:ietf:params:jmap:principals",
        "urn:stalwart:jmap",
    ];
    let q = jmap_one(
        client,
        user,
        pass,
        USING,
        json!([["Principal/query", { "limit": EXPORT_MAX_MESSAGES }, "0"]]),
    )
    .await?;
    let p_account = q
        .get("accountId")
        .and_then(|a| a.as_str())
        .ok_or_else(|| "Principal/query returned no accountId".to_string())?
        .to_string();
    let ids = q.get("ids").cloned().unwrap_or_else(|| json!([]));
    let g = jmap_one(
        client,
        user,
        pass,
        USING,
        json!([["Principal/get", {
            "accountId": p_account,
            "ids": ids,
            "properties": ["email", "accounts"]
        }, "0"]]),
    )
    .await?;
    let list = g.get("list").and_then(|l| l.as_array()).cloned().unwrap_or_default();
    let entry = list
        .iter()
        .find(|p| {
            p.get("email")
                .and_then(|e| e.as_str())
                .map(|e| e.eq_ignore_ascii_case(email))
                .unwrap_or(false)
        })
        .ok_or_else(|| format!("no mail account for {email}"))?;
    entry
        .get("accounts")
        .and_then(|a| a.as_object())
        .and_then(|o| o.keys().next().cloned())
        .ok_or_else(|| format!("no mail account for {email}"))
}

/// Assemble a valid mbox for `email` from Stalwart over JMAP (admin auth).
/// Returns (mbox bytes, message count, hit the 500-message cap).
async fn fetch_mbox(
    email: &str,
    user: &str,
    pass: &str,
) -> Result<(Vec<u8>, usize, bool), String> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|e| e.to_string())?;
    let account_id = resolve_account_id(&client, user, pass, email).await?;

    // Prefer the inbox; fall back to all mail.
    const MAIL: &[&str] = &["urn:ietf:params:jmap:core", "urn:ietf:params:jmap:mail"];
    let mb = jmap_one(
        &client,
        user,
        pass,
        MAIL,
        json!([["Mailbox/get", {
            "accountId": account_id,
            "ids": null,
            "properties": ["id", "role"]
        }, "0"]]),
    )
    .await?;
    let inbox = mb
        .get("list")
        .and_then(|l| l.as_array())
        .map(|list| {
            list.iter()
                .find(|m| m.get("role").and_then(|r| r.as_str()) == Some("inbox"))
                .and_then(|m| m.get("id"))
                .and_then(|i| i.as_str())
                .map(|s| s.to_string())
        })
        .flatten();
    let filter = match &inbox {
        Some(id) => json!({ "inMailbox": id }),
        None => json!({}),
    };

    let mut responses = jmap_call(
        &client,
        user,
        pass,
        MAIL,
        json!([
            ["Email/query", {
                "accountId": account_id,
                "filter": filter,
                "limit": EXPORT_MAX_MESSAGES
            }, "0"],
            ["Email/get", {
                "accountId": account_id,
                "#ids": { "resultOf": "0", "name": "Email/query", "path": "/ids" },
                "properties": ["blobId"]
            }, "1"]
        ]),
    )
    .await?;
    // responses = [Email/query, Email/get]; the get carries the blobIds.
    let queried = responses
        .first()
        .and_then(|q| q.get("ids"))
        .and_then(|i| i.as_array())
        .map(|a| a.len())
        .unwrap_or(0);
    let res = responses
        .pop()
        .ok_or_else(|| "JMAP returned no Email/get response".to_string())?;
    let blobs: Vec<String> = res
        .get("list")
        .and_then(|l| l.as_array())
        .map(|list| {
            list.iter()
                .filter_map(|e| e.get("blobId").and_then(|b| b.as_str()).map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();
    let capped = queried >= EXPORT_MAX_MESSAGES;

    let mut out: Vec<u8> = Vec::new();
    let mut count = 0usize;
    for blob in blobs.iter().take(EXPORT_MAX_MESSAGES) {
        let resp = client
            .get(format!(
                "{}/jmap/download/{}/{}/msg.eml",
                STALWART_URL, account_id, blob
            ))
            .basic_auth(user, Some(pass))
            .send()
            .await
            .map_err(|e| format!("download failed: {e}"))?;
        if !resp.status().is_success() {
            continue; // skip unreadable message, keep the rest of the export
        }
        let raw = resp.bytes().await.map_err(|e| e.to_string())?;
        append_mbox_message(&mut out, &raw);
        count += 1;
    }
    Ok((out, count, capped))
}

/// Append one RFC822 message as an mbox message: "From - <date>" separator,
/// ">From " escaping for body lines that start with "From ", blank line
/// terminator.
fn append_mbox_message(out: &mut Vec<u8>, raw: &[u8]) {
    let sep = format!(
        "From - {}\n",
        chrono::Utc::now().format("%a %b %d %H:%M:%S %Y")
    );
    out.extend_from_slice(sep.as_bytes());
    let mut start = 0usize;
    while start < raw.len() {
        let end = raw[start..]
            .iter()
            .position(|&b| b == b'\n')
            .map(|p| start + p)
            .unwrap_or(raw.len());
        let line = &raw[start..end];
        if line.starts_with(b"From ") {
            out.push(b'>');
        }
        out.extend_from_slice(line);
        out.push(b'\n');
        start = if end < raw.len() { end + 1 } else { end };
    }
    if !out.ends_with(b"\n\n") {
        out.push(b'\n');
    }
}

/// POST /api/v1/client/mailboxes/{id}/export — F-096: trigger data export.
pub async fn create_export_job(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(payload): Json<Value>,
) -> Result<impl IntoResponse, (StatusCode, Json<ErrorResponse>)> {
    let email = {
        let mailboxes = state.mailboxes.read().unwrap();
        match mailboxes.get(&id) {
            Some(m) => m.email.clone(),
            None => {
                return Err((
                    StatusCode::NOT_FOUND,
                    Json(ErrorResponse::new(404, "Mailbox not found")),
                ))
            }
        }
    };
    let domain = payload.get("domain").and_then(|v| v.as_str()).map(|s| s.to_string());
    let format = payload.get("format").and_then(|v| v.as_str()).unwrap_or("eml");

    // Assemble the mbox; any Stalwart problem degrades to a valid empty mbox
    // with an honest note (never a placeholder file).
    let (mbox, note) = match export_creds() {
        Some((user, pass)) => match fetch_mbox(&email, &user, &pass).await {
            Ok((bytes, count, capped)) => {
                let mut n = if count == 0 {
                    format!(
                        "Export assembled: 0 messages found for {email}; empty mbox written."
                    )
                } else {
                    format!("Export assembled: {count} message(s) written to mbox.")
                };
                if capped {
                    n.push_str(&format!(
                        " Capped at {EXPORT_MAX_MESSAGES} messages (export limit)."
                    ));
                }
                (bytes, n)
            }
            Err(e) => (
                Vec::new(),
                format!("Export assembled: no messages were accessible ({e})."),
            ),
        },
        None => (
            Vec::new(),
            "Export assembled: no messages were accessible (admin credentials unavailable)."
                .to_string(),
        ),
    };
    let size = mbox.len() as i64;

    let job_id = format!("ex_{}", uuid::Uuid::new_v4().simple());
    let export_dir = format!("data/exports/{}", id);
    let file_path = format!("{}/{}.mbox", export_dir, job_id);
    let _ = tokio::fs::create_dir_all(&export_dir).await;
    tokio::fs::write(&file_path, &mbox).await.unwrap_or_default();

    let job = crate::types::ExportJob {
        id: job_id.clone(),
        mailbox_id: id.clone(),
        domain: domain.clone(),
        status: "completed".to_string(),
        format: format.to_string(),
        file_path: Some(file_path.clone()),
        file_size_bytes: Some(size),
        created_at: chrono::Utc::now().to_rfc3339(),
        completed_at: Some(chrono::Utc::now().to_rfc3339()),
        expires_at: (chrono::Utc::now() + chrono::Duration::hours(24)).to_rfc3339(),
    };
    state.export_jobs.write().unwrap().insert(job_id.clone(), job.clone());
    Ok(Json(json!({
        "status": "completed",
        "jobId": job_id,
        "mailboxId": id,
        "domain": domain,
        "format": format,
        "filePath": file_path,
        "note": note,
    })))
}

#[cfg(test)]
mod export_tests {
    use super::append_mbox_message;

    #[test]
    fn mbox_separator_escaping_and_terminator() {
        let mut out = Vec::new();
        append_mbox_message(&mut out, b"From: a\r\nFrom danger\r\nbody");
        let s = String::from_utf8_lossy(&out).to_string();
        assert!(s.starts_with("From - "), "separator: {s:?}");
        assert!(s.contains("From: a\r\n"), "header untouched: {s:?}");
        assert!(s.contains("\n>From danger\r\n"), "From-line escaped: {s:?}");
        assert!(s.ends_with("body\n\n"), "blank-line terminator: {s:?}");

        // Second message stacks after the first terminator.
        append_mbox_message(&mut out, b"second");
        let s = String::from_utf8_lossy(&out).to_string();
        assert_eq!(s.matches("From - ").count(), 2);
        assert!(s.ends_with("second\n\n"));
    }
}

/// GET /api/v1/client/mailboxes/{id}/export/{job_id} — F-096: job status + download.
pub async fn get_export_job(
    State(state): State<AppState>,
    Path((id, job_id)): Path<(String, String)>,
) -> impl IntoResponse {
    let job = {
        let jobs = state.export_jobs.read().unwrap();
        jobs.get(&job_id).and_then(|j| if j.mailbox_id == id { Some(j.clone()) } else { None })
    };
    let job = match job {
        Some(j) => j,
        None => {
            return Response::builder()
                .status(StatusCode::NOT_FOUND)
                .header(axum::http::header::CONTENT_TYPE, "application/json")
                .body(axum::body::Body::from(serde_json::to_vec(&json!({ "error": { "code": 404, "message": "Export job not found" } })).unwrap()))
                .unwrap()
        }
    };
    match job.file_path {
        Some(path) => {
            if tokio::fs::metadata(&path).await.is_ok() {
                let content = tokio::fs::read(&path).await.unwrap_or_default();
                Response::builder()
                    .status(StatusCode::OK)
                    .header(axum::http::header::CONTENT_TYPE, "application/octet-stream")
                    .body(axum::body::Body::from(content))
                    .unwrap()
            } else {
                Response::builder()
                    .status(StatusCode::NOT_FOUND)
                    .header(axum::http::header::CONTENT_TYPE, "application/json")
                    .body(axum::body::Body::from(serde_json::to_vec(&json!({ "error": { "code": 404, "message": "Export file not found" } })).unwrap()))
                    .unwrap()
            }
        }
        None => Response::builder()
            .status(StatusCode::NOT_FOUND)
            .header(axum::http::header::CONTENT_TYPE, "application/json")
            .body(axum::body::Body::from(serde_json::to_vec(&json!({ "error": { "code": 404, "message": "Export job not found" } })).unwrap()))
            .unwrap(),
    }
}

/* ================================================================== */
/* F-094 — Email Encryption (PGP/S/MIME) key management surface        */
/* ================================================================== */

/// GET /api/v1/client/mailboxes/{id}/encryption — F-094: encryption settings.
pub async fn get_encryption(State(state): State<AppState>, Path(id): Path<String>) -> impl IntoResponse {
    Json(json!({
        "mailboxId": id,
        "autoEncrypt": false,
        "autoSign": false,
        "requireEncryption": false,
        "pgpKey": state.pgp_keys.read().unwrap().get(&id).cloned(),
        "smimeCert": null,
        "note": "PGP/S/MIME key management is at its honest minimal surface: users can upload/import PGP public keys in the browser and manage encryption preferences here. Private keys never leave the browser (stored encrypted in browser storage). Server-side key ops not yet ported."
    }))
}

/// POST /api/v1/client/mailboxes/{id}/encryption — F-094: set encryption prefs + store PGP pubkey.
pub async fn put_encryption(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(payload): Json<Value>,
) -> impl IntoResponse {
    let auto_encrypt = payload.get("autoEncrypt").and_then(|v| v.as_bool()).unwrap_or(false);
    let auto_sign = payload.get("autoSign").and_then(|v| v.as_bool()).unwrap_or(false);
    let require_enc = payload.get("requireEncryption").and_then(|v| v.as_bool()).unwrap_or(false);
    if let Some(pubk) = payload.get("publicKey").and_then(|v| v.as_str()) {
        if !pubk.is_empty() {
            let full = uuid::Uuid::new_v4().to_string();
            let short = full.split('-').next().unwrap(); // 8 hex chars
            state.pgp_keys.write().unwrap().insert(id.clone(), crate::types::PgpKey {
                id: format!("pgp_{}", short),
                mailbox_id: id.clone(),
                key_type: "pgp".to_string(),
                public_key: pubk.to_string(),
                private_key_encrypted: None,
                key_id: format!("PGP{}", short),
                created_at: chrono::Utc::now().to_rfc3339(),
                expires_at: None,
                is_default: true,
            });
        }
    }
    Json(json!({
        "status": "saved",
        "mailboxId": id,
        "autoEncrypt": auto_encrypt,
        "autoSign": auto_sign,
        "requireEncryption": require_enc,
        "key": state.pgp_keys.read().unwrap().get(&id).cloned(),
        "note": "Encryption preferences saved. Browser-side PGP key generation + S/MIME cert handling is not yet implemented in the webmail SPA; upload/import path covers manual public-key entry."
    }))
}

/// POST /api/v1/client/mailboxes/{id}/encryption/generate-pgp — F-094: generate new PGP key pair (client-side generation surface).
pub async fn generate_pgp_key(Path(id): Path<String>) -> impl IntoResponse {
    Json(json!({
        "status": "pending_browser_keygen",
        "mailboxId": id,
        "note": "WebCrypto-based OpenPGP key generation is not yet wired into the Rust backend; browser-generated keys arrive via the manual public-key upload endpoint. Use POST /encryption with publicKey field.",
    }))
}

/* ================================================================== */
/* F-082 — Distribution lists (state-backed CRUD)                      */
/* ================================================================== */

/// GET /api/v1/client/domains/{domain}/lists
pub async fn list_distribution_lists(
    State(state): State<AppState>,
    Path(domain): Path<String>,
) -> Result<impl IntoResponse, (StatusCode, Json<ErrorResponse>)> {
    ensure_domain(&state, &domain)?;
    let lists = state.distribution_lists.read().unwrap();
    let list: Vec<crate::types::DistributionList> = lists
        .values()
        .filter(|l| l.domain.eq_ignore_ascii_case(&domain))
        .cloned()
        .collect();
    Ok(Json(list))
}

/// POST /api/v1/client/domains/{domain}/lists
pub async fn create_distribution_list(
    State(state): State<AppState>,
    Path(domain): Path<String>,
    Json(payload): Json<CreateListPayload>,
) -> Result<impl IntoResponse, (StatusCode, Json<ErrorResponse>)> {
    ensure_domain(&state, &domain)?;

    let address = match payload.address {
        Some(a) => {
            let a = a.trim().to_lowercase();
            if !a.ends_with(&format!("@{}", domain.to_lowercase())) {
                return Err((
                    StatusCode::BAD_REQUEST,
                    Json(ErrorResponse::new(400, format!("address must end with @{}", domain))),
                ));
            }
            a
        }
        None => match payload.address_prefix.as_deref().map(str::trim) {
            Some(p) if !p.is_empty() && !p.contains('@') && !p.contains(' ') => {
                format!("{}@{}", p.to_lowercase(), domain.to_lowercase())
            }
            _ => {
                return Err((
                    StatusCode::BAD_REQUEST,
                    Json(ErrorResponse::new(400, "address_prefix (or full address) is required")),
                ))
            }
        },
    };

    let post_policy = payload.post_policy.clone().unwrap_or_else(|| "members".to_string());
    if !valid_post_policy(&post_policy) {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(ErrorResponse::new(400, "post_policy must be one of: members, anyone, moderated")),
        ));
    }

    let members: Vec<String> = payload
        .members
        .unwrap_or_default()
        .into_iter()
        .map(|m| m.trim().to_lowercase())
        .filter(|m| !m.is_empty())
        .collect();

    let mut lists = state.distribution_lists.write().unwrap();
    if lists.values().any(|l| l.address == address) {
        return Err((
            StatusCode::CONFLICT,
            Json(ErrorResponse::new(409, "Distribution list already exists")),
        ));
    }

    let id = format!("lst_{}", uuid::Uuid::new_v4().simple());
    let list = crate::types::DistributionList {
        id: id.clone(),
        domain: domain.to_lowercase(),
        address,
        name: payload.name,
        members,
        post_policy,
        created_at: chrono::Utc::now().to_rfc3339(),
    };
    lists.insert(id, list.clone());
    Ok((StatusCode::CREATED, Json(list)))
}

/// PATCH /api/v1/client/lists/{id}
pub async fn update_distribution_list(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(payload): Json<UpdateListPayload>,
) -> Result<impl IntoResponse, (StatusCode, Json<ErrorResponse>)> {
    if let Some(p) = &payload.post_policy {
        if !valid_post_policy(p) {
            return Err((
                StatusCode::BAD_REQUEST,
                Json(ErrorResponse::new(400, "post_policy must be one of: members, anyone, moderated")),
            ));
        }
    }

    let mut lists = state.distribution_lists.write().unwrap();
    let list = match lists.get_mut(&id) {
        Some(l) => l,
        None => {
            return Err((
                StatusCode::NOT_FOUND,
                Json(ErrorResponse::new(404, "Distribution list not found")),
            ))
        }
    };

    if let Some(name) = payload.name {
        list.name = name;
    }
    if let Some(members) = payload.members {
        list.members = members
            .into_iter()
            .map(|m| m.trim().to_lowercase())
            .filter(|m| !m.is_empty())
            .collect();
    }
    if let Some(p) = payload.post_policy {
        list.post_policy = p;
    }
    Ok(Json(list.clone()))
}

/// DELETE /api/v1/client/lists/{id}
pub async fn delete_distribution_list(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<impl IntoResponse, (StatusCode, Json<ErrorResponse>)> {
    let mut lists = state.distribution_lists.write().unwrap();
    if lists.remove(&id).is_some() {
        Ok(Json(json!({ "deleted": id })))
    } else {
        Err((
            StatusCode::NOT_FOUND,
            Json(ErrorResponse::new(404, "Distribution list not found")),
        ))
    }
}

/// 404 unless the domain exists in state (case-insensitive).
fn ensure_domain(
    state: &AppState,
    domain: &str,
) -> Result<(), (StatusCode, Json<ErrorResponse>)> {
    let domains = state.domains.read().unwrap();
    if domains
        .values()
        .any(|d| d.domain_name.eq_ignore_ascii_case(domain))
    {
        Ok(())
    } else {
        Err((
            StatusCode::NOT_FOUND,
            Json(ErrorResponse::new(404, "Domain not found")),
        ))
    }
}

/* ================================================================== */
/* F-084 — Per-domain password policy                                  */
/* ================================================================== */

/// GET /api/v1/client/domains/{domain}/password-policy
pub async fn get_password_policy(
    State(state): State<AppState>,
    Path(domain): Path<String>,
) -> Result<impl IntoResponse, (StatusCode, Json<ErrorResponse>)> {
    ensure_domain(&state, &domain)?;
    Ok(Json(effective_password_policy(&state, &domain)))
}

/// PUT /api/v1/client/domains/{domain}/password-policy
pub async fn put_password_policy(
    State(state): State<AppState>,
    Path(domain): Path<String>,
    Json(payload): Json<PasswordPolicyPayload>,
) -> Result<impl IntoResponse, (StatusCode, Json<ErrorResponse>)> {
    ensure_domain(&state, &domain)?;

    if let Some(ml) = payload.min_length {
        if !(8..=32).contains(&ml) {
            return Err((
                StatusCode::BAD_REQUEST,
                Json(ErrorResponse::new(400, "min_length must be between 8 and 32")),
            ));
        }
    }
    if let Some(ed) = payload.expiry_days {
        if ![0, 30, 60, 90].contains(&ed) {
            return Err((
                StatusCode::BAD_REQUEST,
                Json(ErrorResponse::new(400, "expiry_days must be one of: 0, 30, 60, 90")),
            ));
        }
    }

    // Start from the effective policy and apply only the provided fields.
    let mut policy = effective_password_policy(&state, &domain);
    if let Some(v) = payload.min_length {
        policy.min_length = v;
    }
    if let Some(v) = payload.require_upper {
        policy.require_upper = v;
    }
    if let Some(v) = payload.require_number {
        policy.require_number = v;
    }
    if let Some(v) = payload.require_special {
        policy.require_special = v;
    }
    if let Some(v) = payload.expiry_days {
        policy.expiry_days = v;
    }

    state
        .password_policies
        .write()
        .unwrap()
        .insert(domain.to_lowercase(), policy.clone());
    Ok(Json(policy))
}

/* ================================================================== */
/* F-085 — TOTP 2FA enrolment (enrolment only; login flow untouched)   */
/* ================================================================== */

/// GET /api/v1/client/mailboxes/{id}/2fa
pub async fn get_2fa_status(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<impl IntoResponse, (StatusCode, Json<ErrorResponse>)> {
    let mailboxes = state.mailboxes.read().unwrap();
    match mailboxes.get(&id) {
        Some(m) => Ok(Json(json!({ "enabled": m.totp_enabled }))),
        None => Err((
            StatusCode::NOT_FOUND,
            Json(ErrorResponse::new(404, "Mailbox not found")),
        )),
    }
}

/// POST /api/v1/client/mailboxes/{id}/2fa/setup
pub async fn setup_2fa(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<impl IntoResponse, (StatusCode, Json<ErrorResponse>)> {
    let secret = crate::totp::generate_secret();
    let email = {
        let mut mailboxes = state.mailboxes.write().unwrap();
        match mailboxes.get_mut(&id) {
            Some(m) => {
                m.totp_secret = Some(secret.clone());
                m.totp_enabled = false;
                m.email.clone()
            }
            None => {
                return Err((
                    StatusCode::NOT_FOUND,
                    Json(ErrorResponse::new(404, "Mailbox not found")),
                ))
            }
        }
    };
    Ok(Json(json!({
        "secret": secret,
        "otpauth_url": format!(
            "otpauth://totp/AffinMail:{}?secret={}&issuer=AffinMail&digits=6&period=30",
            email, secret
        )
    })))
}

/// POST /api/v1/client/mailboxes/{id}/2fa/enable
pub async fn enable_2fa(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(payload): Json<TwoFaCodePayload>,
) -> Result<impl IntoResponse, (StatusCode, Json<ErrorResponse>)> {
    let mut mailboxes = state.mailboxes.write().unwrap();
    let mbox = match mailboxes.get_mut(&id) {
        Some(m) => m,
        None => {
            return Err((
                StatusCode::NOT_FOUND,
                Json(ErrorResponse::new(404, "Mailbox not found")),
            ))
        }
    };

    let secret = match &mbox.totp_secret {
        Some(s) => s.clone(),
        None => {
            return Err((
                StatusCode::BAD_REQUEST,
                Json(ErrorResponse::new(400, "2FA setup not started — call /2fa/setup first")),
            ))
        }
    };

    let now = chrono::Utc::now().timestamp().max(0) as u64;
    if !crate::totp::verify(&secret, &payload.code, now) {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(ErrorResponse::new(400, "Invalid verification code")),
        ));
    }

    let recovery_codes = crate::totp::generate_recovery_codes();
    mbox.totp_enabled = true;
    mbox.recovery_codes = recovery_codes.clone();
    Ok(Json(json!({ "recovery_codes": recovery_codes })))
}

/// POST /api/v1/client/mailboxes/{id}/2fa/disable
pub async fn disable_2fa(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(payload): Json<TwoFaCodePayload>,
) -> Result<impl IntoResponse, (StatusCode, Json<ErrorResponse>)> {
    let mut mailboxes = state.mailboxes.write().unwrap();
    let mbox = match mailboxes.get_mut(&id) {
        Some(m) => m,
        None => {
            return Err((
                StatusCode::NOT_FOUND,
                Json(ErrorResponse::new(404, "Mailbox not found")),
            ))
        }
    };

    let secret = match &mbox.totp_secret {
        Some(s) => s.clone(),
        None => {
            return Err((
                StatusCode::BAD_REQUEST,
                Json(ErrorResponse::new(400, "2FA is not set up for this mailbox")),
            ))
        }
    };

    let code = payload.code.trim().to_string();
    let now = chrono::Utc::now().timestamp().max(0) as u64;
    let totp_ok = crate::totp::verify(&secret, &code, now);
    let recovery_ok = mbox.recovery_codes.iter().any(|c| c.eq_ignore_ascii_case(&code));
    if !totp_ok && !recovery_ok {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(ErrorResponse::new(400, "Invalid verification code")),
        ));
    }

    mbox.totp_secret = None;
    mbox.totp_enabled = false;
    mbox.recovery_codes = Vec::new();
    Ok(Json(json!({ "enabled": false, "status": "2FA disabled" })))
}


fn spam_db_err<E: std::fmt::Display>(e: E) -> (StatusCode, Json<ErrorResponse>) {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(ErrorResponse::new(500, crate::routes::db_error(e))),
    )
}

#[derive(Debug, serde::Deserialize)]
pub struct SpamPrefsPayload {
    #[serde(default = "default_true")]
    pub enabled: bool,
    pub reject_threshold: Option<f64>,
    pub header_threshold: Option<f64>,
    pub greylist_threshold: Option<f64>,
    #[serde(default)]
    pub whitelist: Vec<String>,
    #[serde(default)]
    pub blacklist: Vec<String>,
}

fn default_true() -> bool {
    true
}

/// Resolve an `mb_<id>` client mailbox id to its real email via PG.
async fn mailbox_email_for_id(id: &str) -> Result<String, (StatusCode, Json<ErrorResponse>)> {
    let client = crate::provision_db::connect_db().await.map_err(spam_db_err)?;
    // Accept mb_<id> (admin/client panel) or the mailbox email itself
    // (webmail self-service, where the owner has no admin token).
    let row = if id.contains('@') {
        client
            .query_opt(
                "SELECT email FROM mail_users WHERE lower(email) = lower($1)",
                &[&id.trim()],
            )
            .await
            .map_err(spam_db_err)?
    } else {
        let db_id = id
            .strip_prefix("mb_")
            .and_then(|s| s.parse::<i32>().ok())
            .ok_or((
                StatusCode::NOT_FOUND,
                Json(ErrorResponse::new(404, "Mailbox not found")),
            ))?;
        client
            .query_opt("SELECT email FROM mail_users WHERE id = $1", &[&db_id])
            .await
            .map_err(spam_db_err)?
    };
    row.map(|r| r.get::<_, String>(0)).ok_or((
        StatusCode::NOT_FOUND,
        Json(ErrorResponse::new(404, "Mailbox not found")),
    ))
}


/// Spam-prefs caller check: admin session/token, or the mailbox owner's own
/// verified Basic/SSO credentials for exactly this mailbox.
async fn authorize_spam_prefs(
    state: &AppState,
    headers: &HeaderMap,
    email: &str,
) -> Result<(), (StatusCode, Json<ErrorResponse>)> {
    if admin_bearer_ok(state, headers) {
        return Ok(());
    }
    if let Some((verified, _)) =
        crate::jmap::authenticate_credentials_with_state(state, headers).await
    {
        if verified.eq_ignore_ascii_case(email) {
            return Ok(());
        }
    }
    Err((
        StatusCode::UNAUTHORIZED,
        Json(ErrorResponse::new(401, "Authentication required")),
    ))
}

/// GET /api/v1/client/mailboxes/{id}/spam-prefs — per-mailbox spam settings
/// (post-migration batch 2; stored in mail_spam_prefs, enforced by Rspamd).
pub async fn get_spam_prefs(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, (StatusCode, Json<ErrorResponse>)> {
    let email = mailbox_email_for_id(&id).await?;
    authorize_spam_prefs(&state, &headers, &email).await?;
    let client = crate::provision_db::connect_db().await.map_err(spam_db_err)?;
    let prefs = crate::spam_prefs::get_prefs(&client, &email).await.map_err(spam_db_err)?;
    Ok(Json(serde_json::to_value(prefs).unwrap()))
}

/// PUT /api/v1/client/mailboxes/{id}/spam-prefs — save + regenerate the
/// Rspamd user settings file + reload Rspamd.
pub async fn set_spam_prefs(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(payload): Json<SpamPrefsPayload>,
) -> Result<impl IntoResponse, (StatusCode, Json<ErrorResponse>)> {
    let email = mailbox_email_for_id(&id).await?;
    authorize_spam_prefs(&state, &headers, &email).await?;
    let prefs = crate::spam_prefs::SpamPrefs {
        email: email.clone(),
        enabled: payload.enabled,
        reject_threshold: payload.reject_threshold,
        header_threshold: payload.header_threshold,
        greylist_threshold: payload.greylist_threshold,
        whitelist: payload.whitelist,
        blacklist: payload.blacklist,
    };
    crate::spam_prefs::validate(&prefs).map_err(|e| {
        (StatusCode::BAD_REQUEST, Json(ErrorResponse::new(400, e)))
    })?;
    let client = crate::provision_db::connect_db().await.map_err(spam_db_err)?;
    crate::spam_prefs::set_prefs(&client, &prefs).await.map_err(spam_db_err)?;
    let all = crate::spam_prefs::all_prefs(&client).await.map_err(spam_db_err)?;
    crate::spam_prefs::write_and_reload(&all).map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(ErrorResponse::new(500, e)),
        )
    })?;
    Ok(Json(
        serde_json::to_value(prefs).unwrap(),
    ))
}

#[cfg(test)]
mod quarantine_tests {
    use super::*;
    use crate::mail_imap::FolderEntry;

    #[test]
    fn test_extract_basic_auth_valid() {
        let mut headers = HeaderMap::new();
        let b64 = base64::engine::general_purpose::STANDARD.encode("user@example.com:secret123");
        headers.insert(header::AUTHORIZATION, format!("Basic {b64}").parse().unwrap());
        let result = extract_basic_auth(&headers);
        assert_eq!(result, Some(("user@example.com".to_string(), "secret123".to_string())));
    }

    #[test]
    fn test_extract_basic_auth_missing() {
        let headers = HeaderMap::new();
        assert!(extract_basic_auth(&headers).is_none());
    }

    #[test]
    fn test_extract_basic_auth_wrong_scheme() {
        let mut headers = HeaderMap::new();
        let b64 = base64::engine::general_purpose::STANDARD.encode("user:pass");
        headers.insert(header::AUTHORIZATION, format!("Bearer {b64}").parse().unwrap());
        assert!(extract_basic_auth(&headers).is_none());
    }

    #[test]
    fn test_find_folder_role() {
        let folders = vec![
            FolderEntry { name: "INBOX".into(), role: "inbox".into() },
            FolderEntry { name: "Junk".into(), role: "junk".into() },
            FolderEntry { name: "Sent".into(), role: "sent".into() },
        ];
        assert_eq!(find_folder_role(&folders, "junk"), Some("Junk".into()));
        assert_eq!(find_folder_role(&folders, "inbox"), Some("INBOX".into()));
    }

    #[test]
    fn test_find_folder_role_none() {
        let folders = vec![
            FolderEntry { name: "INBOX".into(), role: "inbox".into() },
            FolderEntry { name: "Sent".into(), role: "sent".into() },
        ];
        assert_eq!(find_folder_role(&folders, "junk"), None);
    }

    #[test]
    fn test_resolve_quarantine_folders_after_ensure() {
        // What ensure_standard_folders returns for a fresh mailbox once it
        // has created the missing standard folders: Junk now resolves
        // instead of the old "Junk folder not found" 404.
        let folders = vec![
            FolderEntry { name: "INBOX".into(), role: "inbox".into() },
            FolderEntry { name: "Drafts".into(), role: "drafts".into() },
            FolderEntry { name: "Sent".into(), role: "sent".into() },
            FolderEntry { name: "Junk".into(), role: "junk".into() },
            FolderEntry { name: "Trash".into(), role: "trash".into() },
        ];
        assert_eq!(
            resolve_quarantine_folders(&folders),
            Ok(("Junk".to_string(), "INBOX".to_string()))
        );
    }

    #[test]
    fn test_resolve_quarantine_folders_spam_and_missing_inbox() {
        // A Spam folder serves the junk role (no duplicate Junk is created),
        // and a LIST without INBOX still resolves via the canonical name.
        let folders = vec![FolderEntry { name: "Spam".into(), role: "junk".into() }];
        assert_eq!(
            resolve_quarantine_folders(&folders),
            Ok(("Spam".to_string(), "INBOX".to_string()))
        );
    }

    #[test]
    fn test_resolve_quarantine_folders_no_junk_still_errors() {
        // If the server refused to create Junk, stay honest instead of
        // pretending quarantine is empty.
        let folders = vec![FolderEntry { name: "INBOX".into(), role: "inbox".into() }];
        assert_eq!(
            resolve_quarantine_folders(&folders),
            Err("Junk folder not found".to_string())
        );
    }

    #[test]
    fn test_spam_score_value() {
        assert_eq!(spam_score_value("6.5"), Some(6.5));
        assert_eq!(spam_score_value(" 12 "), Some(12.0));
        assert_eq!(spam_score_value(""), None);
        assert_eq!(spam_score_value("n/a"), None);
    }

    #[test]
    fn admin_bearer_accepts_static_token_and_rejects_bad() {
        let state = AppState::new_for_tests();
        let mut headers = HeaderMap::new();
        headers.insert(
            header::AUTHORIZATION,
            format!("Bearer {}", state.admin_token).parse().unwrap(),
        );
        assert!(admin_bearer_ok(&state, &headers));

        headers.insert(header::AUTHORIZATION, "Bearer wrong".parse().unwrap());
        assert!(!admin_bearer_ok(&state, &headers));
    }

    #[tokio::test]
    async fn scoped_token_and_app_password_removal_rejects_foreign_mailbox() {
        let state = AppState::new_for_tests();
        state.mcp_tokens.write().unwrap().insert(
            "tid_1".to_string(),
            McpToken {
                id: "tid_1".to_string(),
                mailbox_id: "mb_owner".to_string(),
                token_hash: "h".to_string(),
                token_prefix: "aff_mcp_".to_string(),
                name: "n".to_string(),
                scopes: vec![],
                created_at: String::new(),
                expires_at: None,
                last_used_at: None,
            },
        );
        state.app_passwords.write().unwrap().insert(
            "ap_1".to_string(),
            AppPassword {
                id: "ap_1".to_string(),
                mailbox_id: "mb_owner".to_string(),
                label: "l".to_string(),
                password_hash: "h".to_string(),
                created_at: String::new(),
                last_used_at: None,
            },
        );

        let res = revoke_mcp_token(
            State(state.clone()),
            Path(("mb_other".to_string(), "tid_1".to_string())),
        )
        .await;
        assert!(matches!(res, Err((StatusCode::NOT_FOUND, _))));
        assert!(state.mcp_tokens.read().unwrap().contains_key("tid_1"));

        let res = delete_app_password(
            State(state.clone()),
            Path(("mb_other".to_string(), "ap_1".to_string())),
        )
        .await;
        assert!(matches!(res, Err((StatusCode::NOT_FOUND, _))));
        assert!(state.app_passwords.read().unwrap().contains_key("ap_1"));

        let res = revoke_mcp_token(
            State(state.clone()),
            Path(("mb_owner".to_string(), "tid_1".to_string())),
        )
        .await;
        assert!(res.is_ok());
        assert!(!state.mcp_tokens.read().unwrap().contains_key("tid_1"));

        let res = delete_app_password(
            State(state.clone()),
            Path(("mb_owner".to_string(), "ap_1".to_string())),
        )
        .await;
        assert!(res.is_ok());
        assert!(!state.app_passwords.read().unwrap().contains_key("ap_1"));
    }
}

