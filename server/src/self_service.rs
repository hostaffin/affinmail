//! Mailbox-user self-service (webmail Settings): app passwords, AI/MCP
//! tokens and forwarding, all real and scoped to the signed-in mailbox.
//!
//! Storage (PostgreSQL, created idempotently on first use):
//! - `mail_app_passwords`: label + `{BLF-CRYPT}` bcrypt hash. Dovecot's
//!   second SQL passdb (auth-sql.conf.ext) checks this table, so an app
//!   password really signs in over IMAP and SMTP submission (Postfix SASL
//!   goes through the same Dovecot auth). Shown once at creation.
//! - `mail_mcp_tokens`: name + scopes + SHA-256 hash of the token. Shown
//!   once. There is no MCP server endpoint yet, so tokens authenticate
//!   nothing today; the UI says so honestly.
//! - `mail_forwarding`: the mailbox owner's forwarding choice, enforced by
//!   upserting a `mail_aliases` row (Postfix virtual_alias_maps) whose
//!   source is the mailbox address. Keep-copy adds the mailbox itself to
//!   the destination list; Postfix does not re-expand a self-reference.
//!
//! Authorization mirrors spam-prefs: an admin session/token, or the
//! mailbox owner's own verified Basic/SSO credentials for exactly this
//! mailbox. An app password itself may NOT manage these settings (it is a
//! mail-protocol credential, not an account credential).

use axum::{
    extract::{Path, State},
    http::{header, HeaderMap, StatusCode},
    response::IntoResponse,
    Json,
};
use base64::Engine;
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{json, Value};
use tokio_postgres::Client;

use crate::state::AppState;
use crate::types::ErrorResponse;

type ApiError = (StatusCode, Json<ErrorResponse>);
type ApiResult<T> = Result<T, ApiError>;

const MAX_APP_PASSWORDS: i64 = 10;
const MAX_MCP_TOKENS: i64 = 10;
pub const MCP_SCOPES: [&str; 3] = ["mcp:read", "mcp:write", "mcp:send"];

fn err(status: StatusCode, message: impl Into<String>) -> ApiError {
    (status, Json(ErrorResponse::new(status.as_u16(), message)))
}

fn db_err<E: std::fmt::Display>(e: E) -> ApiError {
    err(
        StatusCode::INTERNAL_SERVER_ERROR,
        crate::routes::db_error(e),
    )
}

pub async fn ensure_tables(client: &Client) -> Result<(), String> {
    client
        .batch_execute(
            "CREATE TABLE IF NOT EXISTS mail_app_passwords (
                id text PRIMARY KEY,
                email text NOT NULL,
                label text NOT NULL,
                password_hash text NOT NULL,
                preview text NOT NULL,
                created_at timestamptz NOT NULL DEFAULT now(),
                last_used_at timestamptz
            );
            CREATE INDEX IF NOT EXISTS idx_mail_app_passwords_email
                ON mail_app_passwords (lower(email));
            CREATE TABLE IF NOT EXISTS mail_mcp_tokens (
                id text PRIMARY KEY,
                email text NOT NULL,
                name text NOT NULL,
                token_hash text NOT NULL UNIQUE,
                token_prefix text NOT NULL,
                scopes text[] NOT NULL DEFAULT '{}',
                created_at timestamptz NOT NULL DEFAULT now(),
                last_used_at timestamptz
            );
            CREATE INDEX IF NOT EXISTS idx_mail_mcp_tokens_email
                ON mail_mcp_tokens (lower(email));
            CREATE TABLE IF NOT EXISTS mail_forwarding (
                email text PRIMARY KEY,
                forward_to text,
                keep_copy boolean NOT NULL DEFAULT true,
                updated_at timestamptz NOT NULL DEFAULT now()
            );",
        )
        .await
        .map_err(|e| {
            eprintln!("self_service: ensure_tables failed: {e}");
            "database error".to_string()
        })?;
    Ok(())
}

async fn connect() -> ApiResult<Client> {
    let client = crate::provision_db::connect_db().await.map_err(db_err)?;
    ensure_tables(&client)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(client)
}

fn parse_basic(headers: &HeaderMap) -> Option<(String, String)> {
    let raw = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())?
        .strip_prefix("Basic ")?;
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(raw.trim())
        .ok()?;
    let text = String::from_utf8(decoded).ok()?;
    let (user, pass) = text.split_once(':')?;
    Some((user.to_string(), pass.to_string()))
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

/// Resolve the path id (mailbox email from webmail, or `mb_<id>` from the
/// panels) and authorize the caller for exactly that mailbox.
/// Returns (email, domain_id).
async fn authorize(
    state: &AppState,
    headers: &HeaderMap,
    id: &str,
) -> ApiResult<(Client, String, Option<i32>)> {
    let client = connect().await?;
    let row = if id.contains('@') {
        client
            .query_opt(
                "SELECT email, domain_id FROM mail_users WHERE lower(email) = lower($1)",
                &[&id.trim()],
            )
            .await
            .map_err(db_err)?
    } else {
        let db_id = id
            .strip_prefix("mb_")
            .and_then(|s| s.parse::<i32>().ok())
            .ok_or_else(|| err(StatusCode::NOT_FOUND, "Mailbox not found"))?;
        client
            .query_opt(
                "SELECT email, domain_id FROM mail_users WHERE id = $1",
                &[&db_id],
            )
            .await
            .map_err(db_err)?
    };
    let row = row.ok_or_else(|| err(StatusCode::NOT_FOUND, "Mailbox not found"))?;
    let email: String = row.get(0);
    let domain_id: Option<i32> = row.get(1);

    if admin_bearer_ok(state, headers) {
        return Ok((client, email, domain_id));
    }
    match crate::jmap::authenticate_credentials_with_state(state, headers).await {
        Some((verified, _)) if verified.eq_ignore_ascii_case(&email) => {
            // An app password signs in to Dovecot, so it would pass the
            // check above. It must not manage account settings: require
            // the mailbox password (or an SSO session) for that.
            if let Some((_, presented)) = parse_basic(headers) {
                if !presented.starts_with("aff_cli_")
                    && is_app_password(&client, &email, &presented).await
                {
                    return Err(err(
                        StatusCode::FORBIDDEN,
                        "App passwords cannot manage account settings. Sign in with your mailbox password.",
                    ));
                }
            }
            Ok((client, email, domain_id))
        }
        Some(_) => Err(err(
            StatusCode::FORBIDDEN,
            "These settings belong to a different mailbox.",
        )),
        None => Err(err(StatusCode::UNAUTHORIZED, "Authentication required")),
    }
}

async fn is_app_password(client: &Client, email: &str, presented: &str) -> bool {
    let rows = match client
        .query(
            "SELECT password_hash FROM mail_app_passwords WHERE lower(email) = lower($1)",
            &[&email],
        )
        .await
    {
        Ok(rows) => rows,
        Err(_) => return false,
    };
    rows.iter().any(|r| {
        let hash: String = r.get(0);
        crate::provision_db::verify_password(presented, &hash).unwrap_or(false)
    })
}

fn clean_label(raw: &str, what: &str) -> ApiResult<String> {
    let label = raw.trim();
    if label.is_empty() || label.len() > 80 || label.chars().any(|c| c.is_control()) {
        return Err(err(
            StatusCode::BAD_REQUEST,
            format!("Enter a {what} name (up to 80 characters)."),
        ));
    }
    Ok(label.to_string())
}

fn random_chars(alphabet: &[u8], count: usize) -> String {
    use ring::rand::{SecureRandom, SystemRandom};
    let rng = SystemRandom::new();
    let limit = (256 / alphabet.len()) * alphabet.len();
    let mut out = String::with_capacity(count);
    let mut buf = [0u8; 64];
    while out.len() < count {
        rng.fill(&mut buf).expect("system rng");
        for b in buf {
            if (b as usize) < limit && out.len() < count {
                out.push(alphabet[b as usize % alphabet.len()] as char);
            }
        }
    }
    out
}

fn rfc3339(t: Option<DateTime<Utc>>) -> Option<String> {
    t.map(|v| v.to_rfc3339())
}

/* ---------------------------------------------------------- app passwords */

#[derive(Deserialize)]
pub struct CreateAppPasswordPayload {
    pub label: String,
}

fn app_password_json(row: &tokio_postgres::Row) -> Value {
    json!({
        "id": row.get::<_, String>(0),
        "label": row.get::<_, String>(1),
        "preview": row.get::<_, String>(2),
        "created_at": rfc3339(row.get(3)),
        "last_used_at": rfc3339(row.get(4)),
    })
}

pub async fn list_app_passwords(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> ApiResult<impl IntoResponse> {
    let (client, email, _) = authorize(&state, &headers, &id).await?;
    let rows = client
        .query(
            "SELECT id, label, preview, created_at, last_used_at
             FROM mail_app_passwords WHERE lower(email) = lower($1)
             ORDER BY created_at DESC",
            &[&email],
        )
        .await
        .map_err(db_err)?;
    let list: Vec<Value> = rows.iter().map(app_password_json).collect();
    Ok(Json(json!({ "app_passwords": list, "count": list.len() })))
}

pub async fn create_app_password(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(payload): Json<CreateAppPasswordPayload>,
) -> ApiResult<impl IntoResponse> {
    let (client, email, _) = authorize(&state, &headers, &id).await?;
    let label = clean_label(&payload.label, "app")?;
    let count: i64 = client
        .query_one(
            "SELECT count(*) FROM mail_app_passwords WHERE lower(email) = lower($1)",
            &[&email],
        )
        .await
        .map_err(db_err)?
        .get(0);
    if count >= MAX_APP_PASSWORDS {
        return Err(err(
            StatusCode::BAD_REQUEST,
            format!("You can have at most {MAX_APP_PASSWORDS} app passwords. Revoke one first."),
        ));
    }
    // 16 unambiguous characters, grouped xxxx-xxxx-xxxx-xxxx. The grouped
    // form is the password; only its {BLF-CRYPT} hash is stored, which is
    // what Dovecot's app-password passdb verifies.
    let clean = random_chars(b"abcdefghjkmnpqrstuvwxyz23456789", 16);
    let password = format!(
        "{}-{}-{}-{}",
        &clean[0..4],
        &clean[4..8],
        &clean[8..12],
        &clean[12..16]
    );
    let preview = format!("{}-****-****-{}", &clean[0..4], &clean[12..16]);
    let hash = crate::provision_db::hash_password(&password).map_err(db_err)?;
    let pid = format!("ap_{}", uuid::Uuid::new_v4().simple());
    let row = client
        .query_one(
            "INSERT INTO mail_app_passwords (id, email, label, password_hash, preview)
             VALUES ($1, $2, $3, $4, $5)
             RETURNING id, label, preview, created_at, last_used_at",
            &[&pid, &email, &label, &hash, &preview],
        )
        .await
        .map_err(db_err)?;
    Ok((
        StatusCode::CREATED,
        Json(json!({
            "password": password,
            "entry": app_password_json(&row),
            "note": "Shown once — copy it now. It signs in over IMAP and SMTP submission in place of your mailbox password.",
        })),
    ))
}

pub async fn delete_app_password(
    State(state): State<AppState>,
    Path((id, pid)): Path<(String, String)>,
    headers: HeaderMap,
) -> ApiResult<impl IntoResponse> {
    let (client, email, _) = authorize(&state, &headers, &id).await?;
    let deleted = client
        .execute(
            "DELETE FROM mail_app_passwords WHERE id = $1 AND lower(email) = lower($2)",
            &[&pid, &email],
        )
        .await
        .map_err(db_err)?;
    if deleted == 0 {
        return Err(err(
            StatusCode::NOT_FOUND,
            "App password not found for this mailbox",
        ));
    }
    Ok(Json(json!({ "deleted": pid })))
}

/* -------------------------------------------------------------- MCP tokens */

#[derive(Deserialize)]
pub struct CreateMcpTokenPayload {
    pub name: String,
    pub scopes: Option<Vec<String>>,
}

pub fn validate_scopes(scopes: Option<Vec<String>>) -> ApiResult<Vec<String>> {
    let scopes = scopes.unwrap_or_else(|| vec!["mcp:read".to_string()]);
    if scopes.is_empty() {
        return Err(err(StatusCode::BAD_REQUEST, "Select at least one scope."));
    }
    let mut clean: Vec<String> = Vec::new();
    for scope in &scopes {
        if !MCP_SCOPES.contains(&scope.as_str()) {
            return Err(err(
                StatusCode::BAD_REQUEST,
                format!("Unknown scope: {scope}"),
            ));
        }
        if !clean.contains(scope) {
            clean.push(scope.clone());
        }
    }
    Ok(clean)
}

pub fn hash_token(token: &str) -> String {
    use ring::digest::{digest, SHA256};
    digest(&SHA256, token.as_bytes())
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn mcp_token_json(row: &tokio_postgres::Row) -> Value {
    json!({
        "id": row.get::<_, String>(0),
        "name": row.get::<_, String>(1),
        "token_prefix": row.get::<_, String>(2),
        "scopes": row.get::<_, Vec<String>>(3),
        "created_at": rfc3339(row.get(4)),
        "last_used_at": rfc3339(row.get(5)),
    })
}

const MCP_SELECT: &str = "SELECT id, name, token_prefix, scopes, created_at, last_used_at
     FROM mail_mcp_tokens";

pub async fn list_mcp_tokens(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> ApiResult<impl IntoResponse> {
    let (client, email, _) = authorize(&state, &headers, &id).await?;
    let rows = client
        .query(
            &format!("{MCP_SELECT} WHERE lower(email) = lower($1) ORDER BY created_at DESC"),
            &[&email],
        )
        .await
        .map_err(db_err)?;
    let list: Vec<Value> = rows.iter().map(mcp_token_json).collect();
    Ok(Json(json!({
        "tokens": list,
        "count": list.len(),
        "mcp_endpoint_available": false,
    })))
}

pub async fn create_mcp_token(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(payload): Json<CreateMcpTokenPayload>,
) -> ApiResult<impl IntoResponse> {
    let (client, email, _) = authorize(&state, &headers, &id).await?;
    let name = clean_label(&payload.name, "token")?;
    let scopes = validate_scopes(payload.scopes)?;
    let count: i64 = client
        .query_one(
            "SELECT count(*) FROM mail_mcp_tokens WHERE lower(email) = lower($1)",
            &[&email],
        )
        .await
        .map_err(db_err)?
        .get(0);
    if count >= MAX_MCP_TOKENS {
        return Err(err(
            StatusCode::BAD_REQUEST,
            format!("You can have at most {MAX_MCP_TOKENS} AI tokens. Revoke one first."),
        ));
    }
    let secret = random_chars(
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789",
        32,
    );
    let token = format!("aff_mcp_{secret}");
    let prefix = format!("aff_mcp_{}", &secret[..4]);
    let tid = format!("tid_{}", uuid::Uuid::new_v4().simple());
    let row = client
        .query_one(
            "INSERT INTO mail_mcp_tokens (id, email, name, token_hash, token_prefix, scopes)
             VALUES ($1, $2, $3, $4, $5, $6)
             RETURNING id, name, token_prefix, scopes, created_at, last_used_at",
            &[&tid, &email, &name, &hash_token(&token), &prefix, &scopes],
        )
        .await
        .map_err(db_err)?;
    Ok((
        StatusCode::CREATED,
        Json(json!({
            "token": token,
            "token_meta": mcp_token_json(&row),
            "mcp_endpoint_available": false,
            "note": "Shown once — copy it now. Only a hash is stored.",
        })),
    ))
}

pub async fn revoke_mcp_token(
    State(state): State<AppState>,
    Path((id, tid)): Path<(String, String)>,
    headers: HeaderMap,
) -> ApiResult<impl IntoResponse> {
    let (client, email, _) = authorize(&state, &headers, &id).await?;
    let deleted = client
        .execute(
            "DELETE FROM mail_mcp_tokens WHERE id = $1 AND lower(email) = lower($2)",
            &[&tid, &email],
        )
        .await
        .map_err(db_err)?;
    if deleted == 0 {
        return Err(err(
            StatusCode::NOT_FOUND,
            "Token not found for this mailbox",
        ));
    }
    Ok(Json(json!({ "revoked": tid })))
}

/// No MCP server endpoint exists yet, so there is no token activity to
/// report. Say so instead of inventing a log.
pub async fn list_mcp_activity(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> ApiResult<impl IntoResponse> {
    let (_client, _email, _) = authorize(&state, &headers, &id).await?;
    Ok(Json(json!({
        "activity": [],
        "count": 0,
        "mcp_endpoint_available": false,
        "note": "The AI/MCP endpoint is not available yet, so tokens have no activity.",
    })))
}

/* -------------------------------------------------------------- forwarding */

#[derive(Deserialize)]
pub struct ForwardingPayload {
    pub forward_to: Option<String>,
    pub keep_copy: Option<bool>,
}

/// Pure validation shared by the handler and its tests.
pub fn validate_forwarding(
    own_email: &str,
    forward_to: Option<&str>,
) -> ApiResult<Option<String>> {
    let Some(raw) = forward_to else {
        return Ok(None);
    };
    let dest = raw.trim().to_lowercase();
    if dest.is_empty() {
        return Ok(None);
    }
    if !crate::routes::valid_email_address(&dest) {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "Enter a valid destination email address.",
        ));
    }
    if dest.eq_ignore_ascii_case(own_email) {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "You cannot forward mail to your own address.",
        ));
    }
    Ok(Some(dest))
}

/// The Postfix virtual-alias destination for a forwarding choice.
pub fn alias_destination(own_email: &str, forward_to: &str, keep_copy: bool) -> String {
    if keep_copy {
        format!("{forward_to}, {own_email}")
    } else {
        forward_to.to_string()
    }
}

pub async fn get_forwarding(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> ApiResult<impl IntoResponse> {
    let (client, email, _) = authorize(&state, &headers, &id).await?;
    let row = client
        .query_opt(
            "SELECT forward_to, keep_copy FROM mail_forwarding WHERE lower(email) = lower($1)",
            &[&email],
        )
        .await
        .map_err(db_err)?;
    match row {
        Some(r) => Ok(Json(json!({
            "forward_to": r.get::<_, Option<String>>(0),
            "keep_copy": r.get::<_, bool>(1),
        }))),
        None => Ok(Json(json!({ "forward_to": null, "keep_copy": true }))),
    }
}

pub async fn update_forwarding(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(payload): Json<ForwardingPayload>,
) -> ApiResult<impl IntoResponse> {
    let (client, email, domain_id) = authorize(&state, &headers, &id).await?;
    let forward_to = validate_forwarding(&email, payload.forward_to.as_deref())?;
    let keep_copy = payload.keep_copy.unwrap_or(true);

    if let Some(dest) = &forward_to {
        // Loop guard: refuse a destination that already routes back here,
        // either through its own forwarding choice or an alias row.
        let loops_back: bool = client
            .query_one(
                "SELECT EXISTS(
                     SELECT 1 FROM mail_forwarding
                     WHERE lower(email) = lower($1) AND lower(forward_to) = lower($2)
                 ) OR EXISTS(
                     SELECT 1 FROM mail_aliases
                     WHERE lower(source) = lower($1)
                       AND lower(destination) LIKE '%' || lower($2) || '%'
                 )",
                &[dest, &email],
            )
            .await
            .map_err(db_err)?
            .get(0);
        if loops_back {
            return Err(err(
                StatusCode::BAD_REQUEST,
                "That address already forwards back to you, which would loop. Choose a different destination.",
            ));
        }
    }

    client
        .execute(
            "INSERT INTO mail_forwarding (email, forward_to, keep_copy, updated_at)
             VALUES ($1, $2, $3, now())
             ON CONFLICT (email) DO UPDATE
             SET forward_to = EXCLUDED.forward_to,
                 keep_copy = EXCLUDED.keep_copy,
                 updated_at = now()",
            &[&email, &forward_to, &keep_copy],
        )
        .await
        .map_err(db_err)?;

    // Enforce through Postfix virtual_alias_maps (mail_aliases). The row
    // source is the mailbox address itself; disabling removes the row.
    match &forward_to {
        Some(dest) => {
            let destination = alias_destination(&email, dest, keep_copy);
            client
                .execute(
                    "INSERT INTO mail_aliases (domain_id, source, destination, active)
                     VALUES ($1, $2, $3, true)
                     ON CONFLICT (source) DO UPDATE
                     SET destination = EXCLUDED.destination, active = true",
                    &[&domain_id, &email, &destination],
                )
                .await
                .map_err(db_err)?;
        }
        None => {
            client
                .execute(
                    "DELETE FROM mail_aliases WHERE lower(source) = lower($1)",
                    &[&email],
                )
                .await
                .map_err(db_err)?;
        }
    }

    Ok(Json(json!({
        "status": "success",
        "forward_to": forward_to,
        "keep_copy": keep_copy,
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forwarding_rejects_self_and_garbage() {
        assert!(validate_forwarding("a@demo.local", Some("A@demo.local")).is_err());
        assert!(validate_forwarding("a@demo.local", Some("not-an-email")).is_err());
        assert_eq!(
            validate_forwarding("a@demo.local", Some(" B@demo.local ")).unwrap(),
            Some("b@demo.local".to_string())
        );
        assert_eq!(validate_forwarding("a@demo.local", None).unwrap(), None);
        assert_eq!(
            validate_forwarding("a@demo.local", Some("  ")).unwrap(),
            None
        );
    }

    #[test]
    fn alias_destination_keeps_copy_via_self_reference() {
        assert_eq!(
            alias_destination("a@demo.local", "b@demo.local", true),
            "b@demo.local, a@demo.local"
        );
        assert_eq!(
            alias_destination("a@demo.local", "b@demo.local", false),
            "b@demo.local"
        );
    }

    #[test]
    fn scopes_are_validated_and_deduped() {
        assert_eq!(
            validate_scopes(None).unwrap(),
            vec!["mcp:read".to_string()]
        );
        assert_eq!(
            validate_scopes(Some(vec![
                "mcp:read".into(),
                "mcp:read".into(),
                "mcp:send".into()
            ]))
            .unwrap(),
            vec!["mcp:read".to_string(), "mcp:send".to_string()]
        );
        assert!(validate_scopes(Some(vec![])).is_err());
        assert!(validate_scopes(Some(vec!["admin".into()])).is_err());
    }

    #[test]
    fn token_hash_is_sha256_hex_not_the_token() {
        let hash = hash_token("aff_mcp_secret");
        assert_eq!(hash.len(), 64);
        assert!(hash.chars().all(|c| c.is_ascii_hexdigit()));
        assert!(!hash.contains("secret"));
        assert_ne!(hash, hash_token("aff_mcp_other"));
    }

    #[test]
    fn random_chars_stay_in_alphabet() {
        let s = random_chars(b"abc123", 64);
        assert_eq!(s.len(), 64);
        assert!(s.chars().all(|c| "abc123".contains(c)));
    }
}
