// schedule.rs — server-side scheduled send.
//
// Rows live in `scheduled_messages` (sql/009_scheduled_messages.sql), scoped to
// the sending mailbox account (account_email = mail_users.email). The HTTP
// surface sits under /jmap so it shares the webmail's HTTP Basic mailbox auth
// (email:password, verified against Dovecot). The dispatcher is a tokio
// interval started from main; it claims due pending rows and routes them
// through the exact same send path webmail send uses: SMTP submission then an
// append to Sent. Missed-while-down rows stay pending and are picked up on the
// next tick (catch-up).

use axum::{
    body::Bytes,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{json, Value};
use tokio_postgres::Client;

use crate::{mail_imap, provision_db, state::AppState};

/// A stale dispatcher lease older than this is reclaimed, so a process that
/// died mid-send never hides a message forever.
const LEASE_STALE_SECS: i64 = 300;
/// How often the background loop looks for due rows.
const DEFAULT_DISPATCH_SECS: u64 = 15;
/// Max rows claimed per dispatch tick.
const DISPATCH_BATCH: i64 = 20;

pub const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS scheduled_messages (
    id             UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    account_email  TEXT NOT NULL,
    sender         TEXT NOT NULL,
    to_addrs       TEXT NOT NULL DEFAULT '',
    cc_addrs       TEXT NOT NULL DEFAULT '',
    bcc_addrs      TEXT NOT NULL DEFAULT '',
    subject        TEXT NOT NULL DEFAULT '',
    body           TEXT NOT NULL DEFAULT '',
    html_body      TEXT,
    -- The mailbox password captured at schedule/create time, AES-256-GCM
    -- encrypted with VAULT_KEY (same format as mail_users.secret_vault). The
    -- dispatcher runs without a user session, so it uses this instead of
    -- depending on the mail-users vault (which may be missing or stale).
    password_vault TEXT,
    send_at        TIMESTAMPTZ NOT NULL,
    status         TEXT NOT NULL DEFAULT 'pending'
                   CHECK (status IN ('pending', 'sent', 'failed', 'cancelled')),
    last_error     TEXT,
    locked_at      TIMESTAMPTZ,
    sent_at        TIMESTAMPTZ,
    created_at     TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at     TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
-- Additive for databases that already applied 009 before this column existed.
ALTER TABLE scheduled_messages ADD COLUMN IF NOT EXISTS password_vault TEXT;
CREATE INDEX IF NOT EXISTS idx_scheduled_messages_account
    ON scheduled_messages(account_email, status);
CREATE INDEX IF NOT EXISTS idx_scheduled_messages_due
    ON scheduled_messages(status, send_at)
    WHERE status = 'pending';
"#;

/// Create the table if absent. Used by integration tests against a scratch
/// database/schema; production relies on sql/009 applied at deploy time.
pub async fn ensure_scheduled_schema(client: &Client) -> Result<(), tokio_postgres::Error> {
    client.batch_execute("BEGIN").await?;
    client
        .batch_execute("SELECT pg_advisory_xact_lock(7146202303)")
        .await?;
    match client.batch_execute(SCHEMA_SQL).await {
        Ok(_) => {
            client.batch_execute("COMMIT").await?;
            Ok(())
        }
        Err(e) => {
            let _ = client.batch_execute("ROLLBACK").await;
            Err(e)
        }
    }
}

#[derive(Debug, Clone)]
pub struct ScheduledRow {
    pub id: String,
    pub account_email: String,
    pub sender: String,
    pub to_addrs: String,
    pub cc_addrs: String,
    pub bcc_addrs: String,
    pub subject: String,
    pub body: String,
    pub html_body: Option<String>,
    pub password_vault: Option<String>,
    pub send_at: DateTime<Utc>,
    pub status: String,
    pub last_error: Option<String>,
    pub sent_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

impl ScheduledRow {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "accountEmail": self.account_email,
            "sender": self.sender,
            "to": split_addrs(&self.to_addrs),
            "cc": split_addrs(&self.cc_addrs),
            "bcc": split_addrs(&self.bcc_addrs),
            "subject": self.subject,
            "body": self.body,
            "htmlBody": self.html_body,
            "sendAt": self.send_at.to_rfc3339(),
            "status": self.status,
            "lastError": self.last_error,
            "sentAt": self.sent_at.map(|t| t.to_rfc3339()),
            "createdAt": self.created_at.to_rfc3339(),
        })
    }
}

fn row_from(r: &tokio_postgres::Row) -> ScheduledRow {
    ScheduledRow {
        id: r.get::<_, uuid::Uuid>("id").to_string(),
        account_email: r.get("account_email"),
        sender: r.get("sender"),
        to_addrs: r.get("to_addrs"),
        cc_addrs: r.get("cc_addrs"),
        bcc_addrs: r.get("bcc_addrs"),
        subject: r.get("subject"),
        body: r.get("body"),
        html_body: r.get("html_body"),
        password_vault: r.get("password_vault"),
        send_at: r.get("send_at"),
        status: r.get("status"),
        last_error: r.get("last_error"),
        sent_at: r.get("sent_at"),
        created_at: r.get("created_at"),
    }
}

/// Split a comma separated address list into trimmed, non-empty entries.
pub fn split_addrs(s: &str) -> Vec<String> {
    s.split(',')
        .map(|a| a.trim())
        .filter(|a| !a.is_empty())
        .map(|a| a.to_string())
        .collect()
}

/// Pure due check: pending, at/before `now`, and not currently leased (or the
/// lease is stale).
pub fn is_due(status: &str, send_at: DateTime<Utc>, locked_at: Option<DateTime<Utc>>, now: DateTime<Utc>) -> bool {
    if status != "pending" || send_at > now {
        return false;
    }
    match locked_at {
        None => true,
        Some(locked) => now.signed_duration_since(locked).num_seconds() >= LEASE_STALE_SECS,
    }
}

/// Build RFC822 bytes for a scheduled row. Mirrors the webmail/JMAP builder:
/// plain text, or multipart/alternative when an HTML body is present.
pub fn build_rfc822(sender: &str, to: &[String], cc: &[String], subject: &str, body: &str, html: Option<&str>) -> Vec<u8> {
    let clean = |s: &str| s.replace(['\r', '\n'], " ");
    let mut headers = String::new();
    headers.push_str(&format!("From: {}\r\n", clean(sender)));
    if !to.is_empty() {
        headers.push_str(&format!("To: {}\r\n", clean(&to.join(", "))));
    }
    if !cc.is_empty() {
        headers.push_str(&format!("Cc: {}\r\n", clean(&cc.join(", "))));
    }
    headers.push_str(&format!("Subject: {}\r\n", clean(subject)));
    headers.push_str(&format!("Date: {}\r\n", Utc::now().to_rfc2822()));
    let mid_domain = sender
        .rsplit('@')
        .next()
        .map(|d| d.trim().trim_end_matches('>').to_ascii_lowercase())
        .filter(|d| {
            d.contains('.')
                && d.chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
        })
        .unwrap_or_else(|| "affinmail.local".to_string());
    headers.push_str(&format!(
        "Message-ID: <{}@{}>\r\n",
        uuid::Uuid::new_v4(),
        mid_domain
    ));
    headers.push_str("MIME-Version: 1.0\r\n");

    match html.filter(|h| !h.trim().is_empty()) {
        Some(html) => {
            let boundary = format!("aff-{}", uuid::Uuid::new_v4().simple());
            headers.push_str(&format!(
                "Content-Type: multipart/alternative; boundary=\"{boundary}\"\r\n\r\n"
            ));
            let mut out = format!(
                "{headers}--{boundary}\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n{body}\r\n\r\n--{boundary}\r\nContent-Type: text/html; charset=utf-8\r\n\r\n{html}\r\n\r\n--{boundary}--\r\n"
            );
            out.retain(|c| c != '\0');
            out.into_bytes()
        }
        None => {
            headers.push_str("Content-Type: text/plain; charset=utf-8\r\n\r\n");
            format!("{headers}{body}").into_bytes()
        }
    }
}

/// Why a scheduled row could not be sent. The distinction matters: a retryable
/// failure (e.g. the vault key is not configured yet) keeps the row pending so a
/// later tick can send it; a permanent failure marks it failed with the reason.
#[derive(Debug)]
pub enum SendError {
    Retryable(String),
    Permanent(String),
}

impl SendError {
    pub fn message(&self) -> &str {
        match self {
            SendError::Retryable(m) | SendError::Permanent(m) => m,
        }
    }
    pub fn is_retryable(&self) -> bool {
        matches!(self, SendError::Retryable(_))
    }
}

/// Recover the mailbox's plaintext password from the mail-users vault. Only
/// used as a fallback for rows created before schedule-time password capture.
async fn account_password(client: &Client, email: &str) -> Result<String, SendError> {
    let row = client
        .query_opt(
            "SELECT secret_vault FROM mail_users WHERE email = $1",
            &[&email],
        )
        .await
        .map_err(|e| SendError::Retryable(format!("mail_users lookup failed: {e}")))?;
    let blob = row
        .and_then(|r| r.try_get::<_, Option<String>>("secret_vault").ok().flatten())
        .ok_or_else(|| {
            SendError::Permanent("no stored vault password for mailbox".to_string())
        })?;
    let key = provision_db::vault_key_from_env()
        .ok_or_else(|| SendError::Retryable("VAULT_KEY not configured on this instance".to_string()))?;
    crate::routes::import_mail::decrypt_with_key(&key, &blob).map_err(SendError::Permanent)
}

/// Choose the plaintext password the dispatcher authenticates with. Prefer the
/// password captured when the message was scheduled (the caller's live session
/// password, encrypted at rest) so a missing or stale mail-users vault cannot
/// block dispatch; fall back to the vault for legacy rows that predate capture.
/// Exposed so tests can assert the choice without a live mail stack.
pub async fn resolve_password(client: &Client, row: &ScheduledRow) -> Result<String, SendError> {
    match row.password_vault.as_deref().filter(|b| !b.trim().is_empty()) {
        Some(blob) => {
            let key = provision_db::vault_key_from_env().ok_or_else(|| {
                SendError::Retryable("VAULT_KEY not configured on this instance".to_string())
            })?;
            crate::routes::import_mail::decrypt_with_key(&key, blob).map_err(SendError::Permanent)
        }
        None => account_password(client, &row.account_email).await,
    }
}

/// Send one claimed row through the existing submission path (mail_imap, the
/// single F-052 choke point) and record the outcome. Returns Ok when SMTP
/// accepted the message.
pub async fn send_row(client: &Client, row: &ScheduledRow) -> Result<(), SendError> {
    let password = resolve_password(client, row).await?;
    let to = split_addrs(&row.to_addrs);
    let cc = split_addrs(&row.cc_addrs);
    let bcc = split_addrs(&row.bcc_addrs);
    if to.is_empty() && cc.is_empty() && bcc.is_empty() {
        return Err(SendError::Permanent("no recipients".to_string()));
    }
    let mut rcpts = to.clone();
    rcpts.extend(cc.iter().cloned());
    rcpts.extend(bcc.iter().cloned());

    let rfc822 = build_rfc822(
        &row.sender,
        &to,
        &cc,
        &row.subject,
        &row.body,
        row.html_body.as_deref(),
    );

    mail_imap::send_message(
        row.account_email.clone(),
        password.clone(),
        row.sender.clone(),
        rcpts,
        rfc822.clone(),
    )
    .await
    .map_err(SendError::Permanent)?;

    // Same as webmail send: append the sent copy to Sent. A failure here must
    // not turn an already-accepted delivery into a "failed" row, so it is only
    // logged.
    if let Err(e) =
        mail_imap::append_message(row.account_email.clone(), password, "Sent".to_string(), rfc822)
            .await
    {
        eprintln!("schedule: Sent append failed for {}: {e}", row.id);
    }
    Ok(())
}

/// Claim and send all due rows once. Returns (sent, failed). Exposed so tests
/// can drive a single tick without waiting on the interval.
pub async fn dispatch_once(client: &Client) -> Result<(usize, usize), String> {
    let lease = LEASE_STALE_SECS.to_string();
    let claimed = client
        .query(
            "UPDATE scheduled_messages
                SET locked_at = NOW(), updated_at = NOW()
              WHERE id IN (
                    SELECT id FROM scheduled_messages
                     WHERE status = 'pending'
                       AND send_at <= NOW()
                       AND (locked_at IS NULL OR locked_at < NOW() - ($1::text || ' seconds')::interval)
                     ORDER BY send_at ASC
                     LIMIT $2
                     FOR UPDATE SKIP LOCKED
              )
              RETURNING id, account_email, sender, to_addrs, cc_addrs, bcc_addrs,
                        subject, body, html_body, password_vault, send_at, status,
                        last_error, sent_at, created_at",
            &[&lease, &DISPATCH_BATCH],
        )
        .await
        .map_err(|e| format!("claim due rows failed: {e}"))?;

    let mut sent = 0usize;
    let mut failed = 0usize;
    for r in &claimed {
        let row = row_from(r);
        match send_row(client, &row).await {
            Ok(()) => {
                client
                    .execute(
                        "UPDATE scheduled_messages
                            SET status = 'sent', sent_at = NOW(), locked_at = NULL,
                                last_error = NULL, updated_at = NOW()
                          WHERE id = $1",
                        &[&uuid::Uuid::parse_str(&row.id).map_err(|e| e.to_string())?],
                    )
                    .await
                    .map_err(|e| format!("mark sent failed: {e}"))?;
                sent += 1;
            }
            Err(e) if e.is_retryable() => {
                // Transient (e.g. vault key missing): keep the row pending, record
                // the reason, and release the lease so a later tick retries it.
                client
                    .execute(
                        "UPDATE scheduled_messages
                            SET last_error = $2, locked_at = NULL, updated_at = NOW()
                          WHERE id = $1",
                        &[&uuid::Uuid::parse_str(&row.id).map_err(|e| e.to_string())?, &e.message()],
                    )
                    .await
                    .map_err(|e| format!("mark retry failed: {e}"))?;
            }
            Err(e) => {
                client
                    .execute(
                        "UPDATE scheduled_messages
                            SET status = 'failed', last_error = $2, locked_at = NULL,
                                updated_at = NOW()
                          WHERE id = $1",
                        &[&uuid::Uuid::parse_str(&row.id).map_err(|e| e.to_string())?, &e.message()],
                    )
                    .await
                    .map_err(|e| format!("mark failed failed: {e}"))?;
                failed += 1;
            }
        }
    }
    Ok((sent, failed))
}

/// Background dispatcher loop. No-op without DATABASE_URL. Rows missed while
/// the server was down are still pending with a past send_at, so the first
/// tick after recovery sends them.
pub async fn run_dispatcher() {
    let secs = std::env::var("SCHEDULE_DISPATCH_SECS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .filter(|v| *v > 0)
        .unwrap_or(DEFAULT_DISPATCH_SECS);
    let mut ticker = tokio::time::interval(std::time::Duration::from_secs(secs));
    loop {
        ticker.tick().await;
        if !provision_db::database_configured() {
            continue;
        }
        let client = match provision_db::connect_db().await {
            Ok(c) => c,
            Err(e) => {
                eprintln!("schedule: db connect failed: {e}");
                continue;
            }
        };
        match dispatch_once(&client).await {
            Ok((sent, failed)) if sent + failed > 0 => {
                eprintln!("schedule: dispatched {sent} sent, {failed} failed");
            }
            Ok(_) => {}
            Err(e) => eprintln!("schedule: dispatch tick failed: {e}"),
        }
    }
}

// ---------------------------------------------------------------------------
// HTTP API — /jmap/scheduled (Basic mailbox auth, same as the JMAP surface).
// ---------------------------------------------------------------------------

fn unauthorized() -> Response {
    (
        StatusCode::UNAUTHORIZED,
        Json(json!({ "error": { "code": 401, "message": "valid mailbox credentials required" } })),
    )
        .into_response()
}

async fn auth_email(state: &AppState, headers: &HeaderMap) -> Result<String, Response> {
    crate::jmap::authenticate_credentials_with_state(state, headers)
        .await
        .map(|(email, _)| email)
        .ok_or_else(unauthorized)
}

/// The caller's verified email and live session password. create/update use the
/// password to capture the send credential (encrypted) on the scheduled row.
async fn auth_credentials(
    state: &AppState,
    headers: &HeaderMap,
) -> Result<(String, String), Response> {
    crate::jmap::authenticate_credentials_with_state(state, headers)
        .await
        .ok_or_else(unauthorized)
}

/// Encrypt the caller's current password for storage on a scheduled row. Returns
/// None when the vault key is unavailable; the dispatcher then falls back to the
/// mail-users vault and keeps the row pending on a key error.
fn encrypt_schedule_password(password: &str) -> Option<String> {
    provision_db::vault_encrypt_password(password).ok()
}

#[derive(Debug, Deserialize)]
struct CreateScheduled {
    #[serde(default)]
    to: Vec<String>,
    #[serde(default)]
    cc: Vec<String>,
    #[serde(default)]
    bcc: Vec<String>,
    #[serde(default)]
    subject: String,
    #[serde(default)]
    body: String,
    #[serde(default, rename = "htmlBody")]
    html_body: Option<String>,
    #[serde(rename = "sendAt")]
    send_at: String,
}

#[derive(Debug, Deserialize)]
struct UpdateScheduled {
    #[serde(default, rename = "sendAt")]
    send_at: Option<String>,
    #[serde(default)]
    to: Option<Vec<String>>,
    #[serde(default)]
    cc: Option<Vec<String>>,
    #[serde(default)]
    bcc: Option<Vec<String>>,
    #[serde(default)]
    subject: Option<String>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default, rename = "htmlBody")]
    html_body: Option<String>,
}

fn err(code: StatusCode, msg: impl Into<String>) -> Response {
    (code, Json(json!({ "error": { "code": code.as_u16(), "message": msg.into() } }))).into_response()
}

fn join_addrs(list: &[String]) -> String {
    list.iter()
        .map(|a| a.trim())
        .filter(|a| !a.is_empty())
        .collect::<Vec<_>>()
        .join(", ")
}

fn parse_future(ts: &str) -> Result<DateTime<Utc>, String> {
    let when = DateTime::parse_from_rfc3339(ts)
        .map_err(|_| "sendAt must be an RFC 3339 timestamp".to_string())?
        .with_timezone(&Utc);
    if when <= Utc::now() {
        return Err("sendAt must be in the future".to_string());
    }
    Ok(when)
}

async fn connect_or_500() -> Result<Client, Response> {
    provision_db::connect_db()
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, crate::routes::db_error(e)))
}

/// POST /jmap/scheduled — create a scheduled message.
pub async fn create_scheduled(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let (email, password) = match auth_credentials(&state, &headers).await {
        Ok(c) => c,
        Err(r) => return r,
    };
    let req: CreateScheduled = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(e) => return err(StatusCode::BAD_REQUEST, format!("invalid JSON: {e}")),
    };
    if join_addrs(&req.to).is_empty() && join_addrs(&req.cc).is_empty() && join_addrs(&req.bcc).is_empty() {
        return err(StatusCode::BAD_REQUEST, "at least one recipient is required");
    }
    let send_at = match parse_future(&req.send_at) {
        Ok(t) => t,
        Err(e) => return err(StatusCode::BAD_REQUEST, e),
    };
    let client = match connect_or_500().await {
        Ok(c) => c,
        Err(r) => return r,
    };
    let password_vault = encrypt_schedule_password(&password);
    let row = match client
        .query_one(
            "INSERT INTO scheduled_messages
                 (account_email, sender, to_addrs, cc_addrs, bcc_addrs, subject, body, html_body, password_vault, send_at)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)
             RETURNING id, account_email, sender, to_addrs, cc_addrs, bcc_addrs,
                       subject, body, html_body, password_vault, send_at, status,
                       last_error, sent_at, created_at",
            &[
                &email,
                &email,
                &join_addrs(&req.to),
                &join_addrs(&req.cc),
                &join_addrs(&req.bcc),
                &req.subject,
                &req.body,
                &req.html_body,
                &password_vault,
                &send_at,
            ],
        )
        .await
    {
        Ok(r) => r,
        Err(e) => return err(StatusCode::INTERNAL_SERVER_ERROR, crate::routes::db_error(e)),
    };
    (StatusCode::CREATED, Json(json!({ "scheduled": row_from(&row).to_json() }))).into_response()
}

/// GET /jmap/scheduled — list the caller's scheduled messages (newest send_at).
pub async fn list_scheduled(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let email = match auth_email(&state, &headers).await {
        Ok(e) => e,
        Err(r) => return r,
    };
    let client = match connect_or_500().await {
        Ok(c) => c,
        Err(r) => return r,
    };
    let rows = match client
        .query(
            "SELECT id, account_email, sender, to_addrs, cc_addrs, bcc_addrs,
                    subject, body, html_body, password_vault, send_at, status,
                    last_error, sent_at, created_at
               FROM scheduled_messages
              WHERE account_email = $1
              ORDER BY send_at ASC",
            &[&email],
        )
        .await
    {
        Ok(r) => r,
        Err(e) => return err(StatusCode::INTERNAL_SERVER_ERROR, crate::routes::db_error(e)),
    };
    let list: Vec<Value> = rows.iter().map(|r| row_from(r).to_json()).collect();
    Json(json!({ "list": list })).into_response()
}

/// PUT /jmap/scheduled/{id} — change the time or content of a pending message.
pub async fn update_scheduled(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let (email, password) = match auth_credentials(&state, &headers).await {
        Ok(c) => c,
        Err(r) => return r,
    };
    let req: UpdateScheduled = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(e) => return err(StatusCode::BAD_REQUEST, format!("invalid JSON: {e}")),
    };
    let send_at = match req.send_at.as_deref() {
        Some(ts) => match parse_future(ts) {
            Ok(t) => Some(t),
            Err(e) => return err(StatusCode::BAD_REQUEST, e),
        },
        None => None,
    };
    let Some(id) = uuid::Uuid::parse_str(&id).ok() else {
        return err(StatusCode::NOT_FOUND, "scheduled message not found");
    };
    let client = match connect_or_500().await {
        Ok(c) => c,
        Err(r) => return r,
    };
    // Refresh the captured send credential on edit: the caller is authenticated
    // now, so re-encrypt their current password and keep the stored one if the
    // vault key is unavailable (COALESCE).
    let password_vault = encrypt_schedule_password(&password);
    // Only the owner's pending rows are mutable.
    let row = match client
        .query_opt(
            "UPDATE scheduled_messages
                SET send_at = COALESCE($3, send_at),
                    to_addrs = COALESCE($4, to_addrs),
                    cc_addrs = COALESCE($5, cc_addrs),
                    bcc_addrs = COALESCE($6, bcc_addrs),
                    subject = COALESCE($7, subject),
                    body = COALESCE($8, body),
                    html_body = COALESCE($9, html_body),
                    password_vault = COALESCE($10, password_vault),
                    updated_at = NOW()
              WHERE id = $1 AND account_email = $2 AND status = 'pending'
              RETURNING id, account_email, sender, to_addrs, cc_addrs, bcc_addrs,
                        subject, body, html_body, password_vault, send_at, status,
                        last_error, sent_at, created_at",
            &[
                &id,
                &email,
                &send_at,
                &req.to.as_ref().map(|v| join_addrs(v)),
                &req.cc.as_ref().map(|v| join_addrs(v)),
                &req.bcc.as_ref().map(|v| join_addrs(v)),
                &req.subject,
                &req.body,
                &req.html_body,
                &password_vault,
            ],
        )
        .await
    {
        Ok(Some(r)) => r,
        Ok(None) => return err(StatusCode::NOT_FOUND, "scheduled message not found"),
        Err(e) => return err(StatusCode::INTERNAL_SERVER_ERROR, crate::routes::db_error(e)),
    };
    Json(json!({ "scheduled": row_from(&row).to_json() })).into_response()
}

/// DELETE /jmap/scheduled/{id} — cancel a pending message.
pub async fn cancel_scheduled(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Response {
    let email = match auth_email(&state, &headers).await {
        Ok(e) => e,
        Err(r) => return r,
    };
    let Some(id) = uuid::Uuid::parse_str(&id).ok() else {
        return err(StatusCode::NOT_FOUND, "scheduled message not found");
    };
    let client = match connect_or_500().await {
        Ok(c) => c,
        Err(r) => return r,
    };
    let changed = match client
        .execute(
            "UPDATE scheduled_messages
                SET status = 'cancelled', locked_at = NULL, updated_at = NOW()
              WHERE id = $1 AND account_email = $2 AND status = 'pending'",
            &[&id, &email],
        )
        .await
    {
        Ok(n) => n,
        Err(e) => return err(StatusCode::INTERNAL_SERVER_ERROR, crate::routes::db_error(e)),
    };
    if changed == 0 {
        return err(StatusCode::NOT_FOUND, "scheduled message not found");
    }
    Json(json!({ "cancelled": true })).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    #[test]
    fn due_selection_rules() {
        let now = at("2026-12-03T12:00:00Z");
        // pending + past, no lease -> due
        assert!(is_due("pending", at("2026-12-03T11:00:00Z"), None, now));
        // pending + exactly now -> due
        assert!(is_due("pending", now, None, now));
        // pending + future -> not due
        assert!(!is_due("pending", at("2026-12-03T13:00:00Z"), None, now));
        // non-pending statuses never due
        for s in ["sent", "failed", "cancelled"] {
            assert!(!is_due(s, at("2026-12-03T11:00:00Z"), None, now));
        }
        // fresh lease suppresses; stale lease (>= 5 min) reclaims
        assert!(!is_due("pending", at("2026-12-03T11:00:00Z"), Some(at("2026-12-03T11:59:00Z")), now));
        assert!(is_due("pending", at("2026-12-03T11:00:00Z"), Some(at("2026-12-03T11:54:00Z")), now));
    }

    #[test]
    fn split_and_join_addrs_roundtrip() {
        let raw = " a@x.test , b@x.test,, ";
        let list = split_addrs(raw);
        assert_eq!(list, vec!["a@x.test".to_string(), "b@x.test".to_string()]);
        assert_eq!(join_addrs(&list), "a@x.test, b@x.test");
    }

    #[test]
    fn rfc822_plain_and_multipart() {
        let plain = build_rfc822(
            "me@x.test",
            &["you@x.test".to_string()],
            &[],
            "Hi",
            "hello",
            None,
        );
        let text = String::from_utf8(plain).unwrap();
        assert!(text.starts_with("From: me@x.test\r\n"));
        assert!(text.contains("To: you@x.test\r\n"));
        assert!(text.contains("Subject: Hi\r\n"));
        assert!(text.contains("Content-Type: text/plain"));
        assert!(text.ends_with("hello"));

        let multi = build_rfc822(
            "me@x.test",
            &["you@x.test".to_string()],
            &[],
            "Hi",
            "hello",
            Some("<p>hello</p>"),
        );
        let m = String::from_utf8(multi).unwrap();
        assert!(m.contains("multipart/alternative"));
        assert!(m.contains("text/html"));
        assert!(m.contains("<p>hello</p>"));
    }

    #[test]
    fn only_future_times_are_accepted() {
        assert!(parse_future("2000-01-01T00:00:00Z").is_err());
        assert!(parse_future("not-a-date").is_err());
        let future = (Utc::now() + chrono::Duration::hours(1)).to_rfc3339();
        assert!(parse_future(&future).is_ok());
    }
}
