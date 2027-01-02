// jmap.rs — Batch 3 JMAP layer (RFC 8620/8621 subset) backed by mail_imap.
// The webmail (webmail/src/lib/jmap.ts) talks JMAP to /jmap/session and /jmap/;
// this module answers those two endpoints for accounts present in mail_users.
// Credentials arrive as HTTP Basic (email:password) — the same creds the browser
// already holds in sessionStorage — and are reused for Dovecot IMAP.

use axum::{
    body::Bytes,
    extract::{Path, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use base64::Engine;
use chrono::{TimeZone, Utc};
use mail_parser::{Addr, Address, MessageParser, MimeHeaders, PartType};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use tokio_postgres::Client;
use uuid::Uuid;

use crate::{login_guard, mail_imap, provision_db, state::AppState};


/// Parse `Authorization: Basic base64(email:password)`.
fn parse_basic(headers: &HeaderMap) -> Option<(String, String)> {
    let raw = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let (scheme, b64) = raw.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("Basic") {
        return None;
    }
    let bytes = base64::engine::general_purpose::STANDARD.decode(b64).ok()?;
    let text = String::from_utf8(bytes).ok()?;
    let (email, password) = text.split_once(':')?;
    Some((email.to_string(), password.to_string()))
}

/// Best-effort client IP for the JMAP login throttle (same extraction as the
/// panel/domain login routes: first x-forwarded-for hop, then x-real-ip).
fn client_ip(headers: &HeaderMap) -> String {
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

/// Throttle key for a JMAP mailbox login attempt (IP + email, same shape as
/// the panel/domain keys). Split out so the key format is testable.
fn jmap_throttle_key(ip: &str, email: &str) -> String {
    format!("jmap|{ip}|{}", email.trim().to_lowercase())
}

/// True when the email is a real mailbox in mail_users (DATABASE_URL path).
async fn mailbox_exists(email: &str) -> bool {
    if !provision_db::database_configured() {
        return false;
    }
    let client = match provision_db::connect_db().await {
        Ok(c) => c,
        Err(_) => return false,
    };
    client
        .query_opt("SELECT 1 FROM mail_users WHERE email = $1", &[&email])
        .await
        .ok()
        .flatten()
        .is_some()
}

/// Verify the mailbox password against Dovecot (an IMAP LOGIN under the hood).
async fn verify_credentials(email: &str, password: &str) -> bool {
    mail_imap::list_folders(email.to_string(), password.to_string())
        .await
        .is_ok()
}

fn unauthorized() -> Response {
    (StatusCode::UNAUTHORIZED, "invalid email or password").into_response()
}

/// I-1: resolve a mailbox's real password from the mail-users vault, server-side.
/// Used only to serve a passwordless SSO session — the plaintext never leaves
/// the server (F7 stands: no vault password is returned to the client).
async fn resolve_vault_password(email: &str) -> Option<String> {
    if !provision_db::database_configured() {
        return None;
    }
    let client = provision_db::connect_db().await.ok()?;
    let row = client
        .query_opt(
            "SELECT secret_vault FROM mail_users WHERE email = $1",
            &[&email],
        )
        .await
        .ok()??;
    let blob = row
        .try_get::<_, Option<String>>("secret_vault")
        .ok()
        .flatten()?;
    let key = provision_db::vault_key_from_env()?;
    crate::routes::import_mail::decrypt_with_key(&key, &blob).ok()
}

/// Pure check for a passwordless SSO session token: the token must be live and
/// scoped to exactly this mailbox. Split out so it is testable without a DB or
/// Dovecot.
pub fn sso_session_authorizes(
    sessions: &std::collections::HashMap<String, (String, i64)>,
    email: &str,
    token: &str,
    now: i64,
) -> bool {
    match sessions.get(token) {
        Some((sess_email, expires)) => {
            *expires > now && sess_email.eq_ignore_ascii_case(email)
        }
        None => false,
    }
}

/// Accept either real mailbox credentials or a passwordless SSO session token
/// (minted by sso_exchange). For an SSO token, resolve the vault password
/// server-side so IMAP/SMTP can run without exposing it. Returns the verified
/// email and the real password to use downstream.
pub async fn authenticate_credentials_with_state(
    state: &AppState,
    headers: &HeaderMap,
) -> Option<(String, String)> {
    let (email, password) = parse_basic(headers)?;
    if password.starts_with("aff_cli_") {
        // Passwordless SSO session: token must be live and scoped to this mailbox.
        let authorized = {
            let sessions = state.sso_sessions.read().unwrap();
            sso_session_authorizes(&sessions, &email, &password, chrono::Utc::now().timestamp())
        };
        if !authorized || !mailbox_exists(&email).await {
            return None;
        }
        let real = resolve_vault_password(&email).await?;
        return Some((email, real));
    }
    // Normal path: this is the webmail mailbox login (HTTP Basic). Throttle by
    // IP + email before touching Dovecot, same semantics as panel/domain login
    // (F1). A locked key still answers 401 rather than leaking the lock state.
    let throttle_key = jmap_throttle_key(&client_ip(headers), &email);
    match state.login_throttle.check(&throttle_key) {
        login_guard::Gate::Locked { .. } => return None,
        login_guard::Gate::Allow { delay_ms } if delay_ms > 0 => {
            tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
        }
        _ => {}
    }
    // Verify against Dovecot, keeping the always-run checks (F2).
    let existed = mailbox_exists(&email).await;
    let creds_ok = verify_credentials(&email, &password).await;
    if !existed || !creds_ok {
        state.login_throttle.record_failure(&throttle_key);
        return None;
    }
    state.login_throttle.record_success(&throttle_key);
    Some((email, password))
}

/// GET /jmap/session
pub async fn session(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let (email, _password) = match authenticate_credentials_with_state(&state, &headers).await {
        Some(c) => c,
        None => return unauthorized(),
    };

    let mut accounts = serde_json::Map::new();
    accounts.insert(
        email.clone(),
        json!({ "name": email, "accountCapabilities": {} }),
    );
    let mut primary = serde_json::Map::new();
    primary.insert("urn:ietf:params:jmap:mail".to_string(), json!(email));

    let body = json!({
        "username": email,
        "apiUrl": "/jmap/",
        "uploadUrl": "/jmap/upload/{accountId}/",
        "downloadUrl": "/jmap/download/{accountId}/{blobId}/{name}?type={type}",
        "accounts": Value::Object(accounts),
        "primaryAccounts": Value::Object(primary),
        "capabilities": {
            "urn:ietf:params:jmap:core": {},
            "urn:ietf:params:jmap:mail": {},
            "urn:ietf:params:jmap:submission": {},
            "urn:ietf:params:jmap:quota": {},
            "urn:ietf:params:jmap:calendars": {},
            "urn:ietf:params:jmap:contacts": {},
            "urn:ietf:params:jmap:vacationresponse": {},
            "urn:ietf:params:jmap:sieve": {}
        }
    });
    Json(body).into_response()
}

/// POST /jmap/upload/{accountId}/{name} — store an attachment. The bytes are
/// encoded into the returned blobId (u~...), so no server-side temp storage is
/// used and an upload cannot be read by another account. Credentials and the
/// account id in the URL are both verified before bytes are accepted.
pub async fn upload(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((account, _name)): Path<(String, String)>,
    body: Bytes,
) -> Response {
    let (email, _password) = match authenticate_credentials_with_state(&state, &headers).await {
        Some(c) => c,
        None => return unauthorized(),
    };
    if account != email {
        return (StatusCode::FORBIDDEN, "account mismatch").into_response();
    }
    let ctype = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("application/octet-stream")
        .to_string();
    let blob_id = upload_blob_id(&body);
    Json(json!({
        "accountId": email,
        "blobId": blob_id,
        "type": ctype,
        "size": body.len(),
    }))
    .into_response()
}

/// Dispatch one mail method. Public so integration tests exercise the real
/// JMAP⇄IMAP path without an HTTP auth round trip.
pub async fn dispatch_mail(email: &str, password: &str, name: &str, args: &Value) -> Value {
    match name {
        "Mailbox/get" => mailbox_get(email, password, args).await,
        "Identity/get" => identity_get(email).await,
        "Identity/set" => identity_set(email, args).await,
        "Email/query" => email_query(email, password, args).await,
        "Email/get" => email_get(email, password, args).await,
        "Thread/get" => thread_get(email, password, args).await,
        "Email/set" => email_set(email, password, args).await,
        "EmailSubmission/set" => email_submission_set(email, password, args).await,
        "Quota/get" => quota_get(email, password, args).await,
        other => json!({ "type": "unknownMethod", "description": format!("unsupported JMAP method: {other}") }),
    }
}

/// POST /jmap/ — methodCalls dispatch.
pub async fn jmap(State(state): State<AppState>, headers: HeaderMap, body: Bytes) -> Response {
    let (email, password) = match authenticate_credentials_with_state(&state, &headers).await {
        Some(c) => c,
        None => return unauthorized(),
    };

    let req: Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                format!("invalid JMAP request body: {e}"),
            )
                .into_response()
        }
    };

    let calls = req
        .get("methodCalls")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    let mut responses = Vec::with_capacity(calls.len());
    // RFC 8620 §5.3: later calls may reference earlier results via "#args"
    // (the webmail's CalendarEvent/get and ContactCard/get both do). Keep the
    // arguments of each prior response keyed by its call id so they resolve.
    let mut prior: HashMap<String, Value> = HashMap::new();
    for call in calls {
        let name = call.get(0).and_then(|v| v.as_str()).unwrap_or("");
        let raw_args = call.get(1).cloned().unwrap_or(Value::Null);
        let args = resolve_result_refs(&raw_args, &prior);
        let cid = call.get(2).cloned().unwrap_or(Value::Null);

        let resp = match name {
            "Mailbox/set" => {
                let result = mailbox_set(&email, &password, &args).await;
                json!(["Mailbox/set", result, cid])
            }
            "Calendar/get" | "CalendarEvent/query" | "CalendarEvent/get"
            | "CalendarEvent/set" | "AddressBook/get" | "ContactCard/query"
            | "ContactCard/get" | "ContactCard/set"
            | "VacationResponse/get" | "VacationResponse/set"
            | "SieveScript/get" | "SieveScript/set" => {
                let result = collab_method(&email, name, &args).await;
                json!([name, result, cid])
            }
            "Mailbox/get" | "Identity/get" | "Identity/set" | "Email/query" | "Email/get" | "Thread/get"
            | "Email/set" | "EmailSubmission/set" | "Quota/get" => {
                let result = dispatch_mail(&email, &password, name, &args).await;
                json!([name, result, cid])
            }
            other => json!([
                "error",
                {
                    "type": "unknownMethod",
                    "description": format!("unsupported JMAP method: {other}")
                },
                cid
            ]),
        };
        // Record the response arguments for back-reference resolution.
        if let (Some(key), Some(arr)) = (cid.as_str(), resp.as_array()) {
            if arr.len() > 1 {
                prior.insert(key.to_string(), arr[1].clone());
            }
        }
        responses.push(resp);
    }

    Json(json!({ "methodResponses": responses })).into_response()
}

async fn mailbox_get(email: &str, password: &str, _args: &Value) -> Value {
    // One pooled checkout: list + ensure standard role folders + STATUS
    // counts. The old path paid a LOGIN for auth verify, one for ensure
    // and one for counts, plus two SEARCHes per folder.
    let rows = mail_imap::mailbox_list_with_counts(email.to_string(), password.to_string())
        .await
        .unwrap_or_default();
    let mut list = Vec::with_capacity(rows.len());
    for (f, total, unseen) in rows {
        let role = if f.role == "other" {
            Value::Null
        } else {
            json!(f.role)
        };
        list.push(json!({
            "id": f.name,
            "name": f.name,
            "role": role,
            "parentId": Value::Null,
            "totalEmails": total,
            "unreadEmails": unseen,
            "isSubscribed": true,
        }));
    }

    json!({ "list": list, "notFound": [] })
}

/// Mailbox ids are IMAP folder names, so create/rename/delete map directly
/// onto IMAP folder operations. Only `name` is writable; role/parent are
/// server-derived and ignored if sent.
async fn mailbox_set(email: &str, password: &str, args: &Value) -> Value {
    let mut created = serde_json::Map::new();
    let mut not_created = serde_json::Map::new();
    let mut updated = serde_json::Map::new();
    let mut not_updated = serde_json::Map::new();
    let mut destroyed = Vec::new();
    let mut not_destroyed = serde_json::Map::new();

    if let Some(Value::Object(map)) = args.get("create") {
        for (client_id, obj) in map {
            let name = obj.get("name").and_then(|v| v.as_str()).map(|s| s.trim()).unwrap_or("");
            if name.is_empty() {
                not_created.insert(client_id.clone(), json!({ "type": "invalidArguments", "description": "name required" }));
                continue;
            }
            match mail_imap::create_folder(email.to_string(), password.to_string(), name.to_string()).await {
                Ok(_) => {
                    created.insert(client_id.clone(), json!({ "id": name }));
                }
                Err(e) => {
                    not_created.insert(client_id.clone(), json!({ "type": "serverFail", "description": e }));
                }
            }
        }
    }

    if let Some(Value::Object(map)) = args.get("update") {
        for (id, patch) in map {
            let new_name = patch.get("name").and_then(|v| v.as_str()).map(|s| s.trim()).filter(|s| !s.is_empty());
            let Some(new_name) = new_name else {
                updated.insert(id.clone(), Value::Null);
                continue;
            };
            if new_name == id {
                updated.insert(id.clone(), Value::Null);
                continue;
            }
            match mail_imap::rename_folder(email.to_string(), password.to_string(), id.clone(), new_name.to_string()).await {
                Ok(_) => {
                    updated.insert(id.clone(), Value::Null);
                }
                Err(e) => {
                    not_updated.insert(id.clone(), json!({ "type": "serverFail", "description": e }));
                }
            }
        }
    }

    if let Some(Value::Array(ids)) = args.get("destroy") {
        for id in ids {
            let Some(name) = id.as_str() else { continue };
            match mail_imap::delete_folder(email.to_string(), password.to_string(), name.to_string()).await {
                Ok(_) => destroyed.push(json!(name)),
                Err(e) => {
                    not_destroyed.insert(name.to_string(), json!({ "type": "serverFail", "description": e }));
                }
            }
        }
    }

    json!({
        "accountId": email,
        "created": Value::Object(created),
        "notCreated": Value::Object(not_created),
        "updated": Value::Object(updated),
        "notUpdated": Value::Object(not_updated),
        "destroyed": destroyed,
        "notDestroyed": Value::Object(not_destroyed),
    })
}

async fn ensure_profile_table(client: &Client) -> Result<(), String> {
    client.batch_execute(
        "CREATE TABLE IF NOT EXISTS mail_profiles (
            email text PRIMARY KEY,
            display_name text NOT NULL DEFAULT '',
            reply_to text NOT NULL DEFAULT '',
            signature text NOT NULL DEFAULT '',
            language text NOT NULL DEFAULT 'en',
            timezone text NOT NULL DEFAULT 'UTC',
            updated_at timestamptz NOT NULL DEFAULT now()
        );",
    ).await.map_err(|e| e.to_string())
}

fn valid_profile(language: &str, timezone: &str, reply_to: &str) -> bool {
    matches!(language, "en" | "bn")
        && !timezone.is_empty() && timezone.len() <= 80
        && timezone.chars().all(|c| c.is_ascii_alphanumeric() || "/_+-".contains(c))
        && (reply_to.is_empty() || (reply_to.contains('@') && !reply_to.contains(char::is_whitespace)))
}

async fn identity_get(email: &str) -> Value {
    let mut profile = json!({
        "id": "1", "email": email, "name": "", "replyTo": "",
        "signature": "", "language": "en", "timezone": "UTC"
    });
    if provision_db::database_configured() {
        if let Ok(client) = provision_db::connect_db().await {
            if ensure_profile_table(&client).await.is_ok() {
                if let Ok(Some(row)) = client.query_opt(
                    "SELECT display_name, reply_to, signature, language, timezone FROM mail_profiles WHERE lower(email)=lower($1)",
                    &[&email],
                ).await {
                    profile["name"] = json!(row.get::<_, String>(0));
                    profile["replyTo"] = json!(row.get::<_, String>(1));
                    profile["signature"] = json!(row.get::<_, String>(2));
                    profile["language"] = json!(row.get::<_, String>(3));
                    profile["timezone"] = json!(row.get::<_, String>(4));
                }
            }
        }
    }
    json!({ "list": [profile], "notFound": [] })
}

async fn identity_set(email: &str, args: &Value) -> Value {
    let mut updated = serde_json::Map::new();
    let mut not_updated = serde_json::Map::new();
    if let Some(Value::Object(map)) = args.get("update") {
        for (id, patch) in map {
            if id != "1" {
                not_updated.insert(id.clone(), json!({"type":"notFound","description":"identity not found"}));
                continue;
            }
            let get = |k: &str| patch.get(k).and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
            let (name, reply_to, signature, language, timezone) =
                (get("name"), get("replyTo"), get("signature"), get("language"), get("timezone"));
            if name.len() > 120 || signature.len() > 2000 || !valid_profile(&language, &timezone, &reply_to) {
                not_updated.insert(id.clone(), json!({"type":"invalidArguments","description":"check profile fields"}));
                continue;
            }
            let result = async {
                let client = provision_db::connect_db().await.map_err(|e| e.to_string())?;
                ensure_profile_table(&client).await?;
                client.execute(
                    "INSERT INTO mail_profiles (email,display_name,reply_to,signature,language,timezone,updated_at)
                     VALUES ($1,$2,$3,$4,$5,$6,now())
                     ON CONFLICT (email) DO UPDATE SET display_name=$2,reply_to=$3,signature=$4,language=$5,timezone=$6,updated_at=now()",
                    &[&email,&name,&reply_to,&signature,&language,&timezone],
                ).await.map_err(|e| e.to_string())?;
                Ok::<(), String>(())
            }.await;
            match result {
                Ok(()) => { updated.insert(id.clone(), Value::Null); }
                Err(e) => { not_updated.insert(id.clone(), json!({"type":"serverFail","description":e})); }
            }
        }
    }
    json!({"accountId": email, "updated": Value::Object(updated), "notUpdated": Value::Object(not_updated)})
}

/// Flatten a JMAP filter (single condition or AND of conditions) into
/// (inMailbox, [fields], hasKeyword). Only the conditions the webmail can send
/// are honoured; unknown keys are ignored so a client extension never breaks
/// the basic search.
fn flatten_filter(filter: Option<&Value>) -> (Option<String>, Vec<mail_imap::SearchField>, Option<String>) {
    let mut mailbox = None;
    let mut fields: Vec<mail_imap::SearchField> = Vec::new();
    let mut keyword = None;
    let mut visit = |cond: &Value| {
        let Some(obj) = cond.as_object() else { return };
        for (key, val) in obj {
            let Some(val) = val.as_str() else { continue };
            match key.as_str() {
                "inMailbox" => mailbox = Some(val.to_string()),
                "text" => fields.push(mail_imap::SearchField { key: "TEXT".into(), value: val.into() }),
                "from" => fields.push(mail_imap::SearchField { key: "FROM".into(), value: val.into() }),
                "to" => fields.push(mail_imap::SearchField { key: "TO".into(), value: val.into() }),
                "subject" => fields.push(mail_imap::SearchField { key: "SUBJECT".into(), value: val.into() }),
                "body" => fields.push(mail_imap::SearchField { key: "BODY".into(), value: val.into() }),
                // JMAP date filter (YYYY-MM-DD or full RFC3339) → IMAP SINCE/BEFORE,
                // which take the DD-Mon-YYYY form. A bad date is ignored.
                "after" => {
                    if let Some(d) = imap_search_date(val) {
                        fields.push(mail_imap::SearchField { key: "SINCE".into(), value: d });
                    }
                }
                "before" => {
                    if let Some(d) = imap_search_date(val) {
                        fields.push(mail_imap::SearchField { key: "BEFORE".into(), value: d });
                    }
                }
                "hasKeyword" => keyword = Some(val.to_string()),
                _ => {}
            }
        }
    };
    match filter {
        Some(f) => {
            if let Some(conds) = f.get("conditions").and_then(|c| c.as_array()) {
                for cond in conds {
                    visit(cond);
                }
            } else {
                visit(f);
            }
        }
        None => {}
    }
    (mailbox, fields, keyword)
}

/// Convert an ISO date (`2026-12-04` or full RFC3339) to the `DD-Mon-YYYY`
/// form IMAP SINCE/BEFORE expect. Returns None on an unparseable value so the
/// caller silently drops the condition rather than failing the whole search.
fn imap_search_date(value: &str) -> Option<String> {
    let date = chrono::NaiveDate::parse_from_str(value.get(..10)?, "%Y-%m-%d").ok()?;
    Some(date.format("%d-%b-%Y").to_string())
}

/// Folders an Email/query searches: the named mailbox, or every mailbox
/// when the filter has none (keyword folders like Starred/Snoozed and text
/// search span the whole account). Defaulting to INBOX hid starred mail
/// elsewhere and made global search silently inbox-only. (The live path
/// passes `None` to search_fields_multi, which lists folders itself;
/// this stays as the documented/tested scope rule.)
#[cfg(test)]
fn query_folders(mailbox: Option<String>, all_folders: Vec<String>) -> Vec<String> {
    match mailbox {
        Some(folder) => vec![folder],
        None => all_folders,
    }
}

async fn email_query(email: &str, password: &str, args: &Value) -> Value {
    let (mailbox, fields, keyword) = flatten_filter(args.get("filter"));
    let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(100) as usize;
    let position = args.get("position").and_then(|v| v.as_u64()).unwrap_or(0) as usize;

    // Every folder searched over ONE IMAP session (folder list included
    // when the filter names no mailbox). The old one-login-per-folder
    // fan-out cost ~0.35s per folder and made global search take ~3.9s
    // on a near-empty mailbox.
    let folders = mailbox.map(|folder| vec![folder]);
    let per_folder = mail_imap::search_fields_multi(
        email.to_string(),
        password.to_string(),
        folders,
        fields,
        keyword,
    )
    .await
    .unwrap_or_default();
    let ids: Vec<String> = per_folder
        .into_iter()
        .flat_map(|(folder, uids)| {
            uids.into_iter()
                .map(move |uid| format!("{}:{}", folder, uid))
        })
        .collect();

    let total = ids.len();
    let ids: Vec<String> = ids.into_iter().skip(position).take(limit).collect();

    json!({
        "accountId": email,
        "queryState": "0",
        "canCalculateChanges": false,
        "position": position,
        "total": total,
        "ids": ids,
    })
}

async fn email_get(email: &str, password: &str, args: &Value) -> Value {
    let ids = args
        .get("ids")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str())
                .map(|s| s.to_string())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    // Parse ids first, then fetch every message + its flags over ONE
    // IMAP session. The old loop opened two logins per message (fetch,
    // then flags), so a 2-result search page cost ~1.8s in Email/get
    // alone and a 50-result page would cost tens of seconds.
    let mut parsed_ids: Vec<Option<(String, u32)>> = Vec::with_capacity(ids.len());
    let mut fetch_ids: Vec<(String, u32)> = Vec::new();
    for id in &ids {
        let parsed = id
            .split_once(':')
            .and_then(|(folder, uid_str)| {
                uid_str
                    .parse::<u32>()
                    .ok()
                    .map(|uid| (folder.to_string(), uid))
            });
        if let Some(pair) = &parsed {
            fetch_ids.push(pair.clone());
        }
        parsed_ids.push(parsed);
    }
    // Properties-aware: the list view asks for preview/hasAttachment but no
    // body, so partial-fetch and omit bodyValues (they duplicated the full
    // text+html body into every list row). Thread/open asks for bodyValues
    // and still gets the full message. No `properties` = JMAP default (all).
    let properties: Option<Vec<String>> = args.get("properties").and_then(|v| v.as_array()).map(|arr| {
        arr.iter().filter_map(|v| v.as_str().map(|x| x.to_string())).collect()
    });
    let wants_body = match &properties {
        None => true,
        Some(props) => props.iter().any(|p| matches!(p.as_str(), "bodyValues" | "textBody" | "htmlBody"))
            || args.get("fetchTextBodyValues").and_then(|v| v.as_bool()).unwrap_or(false)
            || args.get("fetchHTMLBodyValues").and_then(|v| v.as_bool()).unwrap_or(false),
    };
    let fetched = mail_imap::fetch_messages(email.to_string(), password.to_string(), fetch_ids, wants_body)
        .await
        .unwrap_or_default();
    let mut fetched_iter = fetched.into_iter();

    let mut list = Vec::new();
    let mut not_found = Vec::new();
    for (id, parsed) in ids.into_iter().zip(parsed_ids) {
        let Some((folder, uid)) = parsed else {
            not_found.push(id);
            continue;
        };
        let Some(Some(msg)) = fetched_iter.next() else {
            not_found.push(id);
            continue;
        };
        let truncated = (msg.raw.len() as u64) < msg.size as u64;
        match parse_rfc822_to_jmap(&msg.raw, &folder, uid, &msg.flags, wants_body) {
            Some(mut e) => {
                // Partial fetch may cut before the attachment part; a
                // truncated multipart/mixed message still has its paperclip.
                if truncated
                    && e.get("hasAttachment").and_then(|v| v.as_bool()) == Some(false)
                    && String::from_utf8_lossy(&msg.raw)
                        .to_ascii_lowercase()
                        .contains("multipart/mixed")
                {
                    e["hasAttachment"] = json!(true);
                }
                if let Some(props) = &properties {
                    if let Some(obj) = e.as_object_mut() {
                        obj.retain(|k, _| k == "id" || k == "threadId" || props.iter().any(|p| p == k));
                    }
                }
                list.push(e);
            }
            None => not_found.push(id),
        }
    }

    json!({
        "accountId": email,
        "list": list,
        "notFound": not_found,
    })
}

/// GET /jmap/download/{accountId}/{blobId}/{name}
/// `blobId` is `<folder>:<uid>:<index>` (see `attachments_to_json`). The raw
/// message is refetched and the MIME part streamed back — the only honest way
/// to serve a real attachment through the IMAP-backed store.
pub async fn download(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((account_id, blob_id, name)): Path<(String, String, String)>,
) -> Response {
    let (email, password) = match authenticate_credentials_with_state(&state, &headers).await {
        Some(c) => c,
        None => return unauthorized(),
    };
    if account_id != email {
        return unauthorized();
    }

    let (bytes, ctype) = if let Some((folder, uid, part_id)) = decode_message_blob(&blob_id) {
        let raw = match mail_imap::fetch_message(
            email.clone(),
            password.clone(),
            folder,
            uid,
        )
        .await
        {
            Ok(b) => b,
            Err(_) => return (StatusCode::NOT_FOUND, "message not found").into_response(),
        };
        let parsed = match MessageParser::default().parse(&raw) {
            Some(m) => m,
            None => return (StatusCode::NOT_FOUND, "unparseable message").into_response(),
        };
        let Some(part) = parsed.part(part_id) else {
            return (StatusCode::NOT_FOUND, "part not found").into_response();
        };
        let ctype = part
            .content_type()
            .map(|ct| match ct.subtype() {
                Some(sub) => format!("{}/{}", ct.ctype(), sub),
                None => ct.ctype().to_string(),
            })
            .unwrap_or_else(|| "application/octet-stream".to_string());
        match part_body_bytes(part) {
            Some(b) => (b, ctype),
            None => return (StatusCode::NOT_FOUND, "part has no content").into_response(),
        }
    } else if let Some(bytes) = decode_upload_blob(&blob_id) {
        (bytes, "application/octet-stream".to_string())
    } else {
        return (StatusCode::NOT_FOUND, "unknown blob").into_response();
    };

    let download_name = if name.trim().is_empty() {
        "attachment".to_string()
    } else {
        name
    };
    let filename = download_name.replace(['"', '\r', '\n'], "_");
    let mut resp = Response::new(axum::body::Body::from(bytes));
    let h = resp.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_str(&ctype).unwrap_or(HeaderValue::from_static("application/octet-stream")),
    );
    h.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_str(&format!("attachment; filename=\"{filename}\""))
            .unwrap_or(HeaderValue::from_static("attachment")),
    );
    resp
}

async fn thread_get(email: &str, _password: &str, args: &Value) -> Value {
    let ids = args
        .get("ids")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str())
                .map(|s| s.to_string())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    let mut list = Vec::new();
    for id in ids {
        list.push(json!({
            "id": id,
            "emailIds": [id],
        }));
    }

    json!({
        "accountId": email,
        "list": list,
        "notFound": [],
    })
}

fn addr_to_json(addr: &Addr) -> Value {
    json!({
        "name": addr.name.as_ref().map(|n| n.to_string()),
        "email": addr.address.as_ref().map(|a| a.to_string()),
    })
}

fn address_list_to_json(addr_opt: Option<&Address>) -> Value {
    match addr_opt {
        None => Value::Array(Vec::new()),
        Some(Address::List(addrs)) => {
            Value::Array(addrs.iter().map(addr_to_json).collect())
        }
        Some(Address::Group(groups)) => {
            let mut all: Vec<Value> = Vec::new();
            for g in groups {
                all.extend(g.addresses.iter().map(addr_to_json));
            }
            Value::Array(all)
        }
    }
}

fn mail_parser_date_to_rfc3339(dt: &mail_parser::DateTime) -> String {
    // Build chrono DateTime from mail_parser DateTime fields
    let mut sign = 1i32;
    if dt.tz_before_gmt {
        sign = -1;
    }
    let offset_minutes =
        sign * ((dt.tz_hour as i32) * 60 + dt.tz_minute as i32);
    let naive = chrono::NaiveDate::from_ymd_opt(
        dt.year as i32,
        dt.month as u32,
        dt.day as u32,
    )
    .and_then(|d| d.and_hms_opt(dt.hour as u32, dt.minute as u32, dt.second as u32));
    match naive {
        Some(nd) => Utc
            .from_utc_datetime(&nd)
            .checked_sub_signed(chrono::Duration::minutes(offset_minutes as i64))
            .unwrap_or_else(|| Utc::now())
            .to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        None => Utc::now().to_rfc3339(),
    }
}

fn keywords_from_flags(flags: &[String]) -> Value {
    let mut keywords = serde_json::Map::new();
    for flag in flags {
        match flag.as_str() {
            "\\Seen" => {
                keywords.insert("$seen".to_string(), json!(true));
            }
            "\\Answered" => {
                keywords.insert("$answered".to_string(), json!(true));
            }
            "\\Flagged" => {
                keywords.insert("$flagged".to_string(), json!(true));
            }
            "\\Deleted" => {
                keywords.insert("$deleted".to_string(), json!(true));
            }
            "\\Draft" => {
                keywords.insert("$draft".to_string(), json!(true));
            }
            _ => {
                // custom keyword / other flag - record as-is under its name
                keywords.insert(flag.to_string(), json!(true));
            }
        }
    }
    Value::Object(keywords)
}

/// One method's result inside an `Authentication-Results` header.
#[derive(Debug, Clone, PartialEq)]
struct AuthMethod {
    result: String,
    domain: Option<String>,
    key_bits: Option<u32>,
}

/// Display rank for an auth result: a `pass` must win over any other
/// observation when several hops stamped their own Authentication-Results.
fn auth_result_rank(result: &str) -> u8 {
    match result.to_ascii_lowercase().as_str() {
        "pass" => 0,
        "fail" | "hardfail" => 1,
        "softfail" => 2,
        "neutral" => 3,
        "temperror" => 4,
        "permerror" => 5,
        "policy" => 6,
        "none" => 7,
        _ => 8,
    }
}

/// Read `name=value` from a clause; the value ends at whitespace or `;()`
/// and the `name` must sit on a token boundary.
fn auth_prop(clause: &str, name: &str) -> Option<String> {
    let lower = clause.to_ascii_lowercase();
    let needle = format!("{name}=");
    let mut from = 0usize;
    while let Some(rel) = lower[from..].find(&needle) {
        let start = from + rel;
        let boundary = start == 0
            || clause[..start]
                .chars()
                .last()
                .map(|c| c.is_whitespace() || c == ';' || c == '(')
                .unwrap_or(true);
        if boundary {
            let val: String = clause[start + needle.len()..]
                .chars()
                .take_while(|c| !c.is_whitespace() && *c != ';' && *c != '(' && *c != ')')
                .collect();
            if !val.is_empty() {
                return Some(val);
            }
        }
        from = start + needle.len();
    }
    None
}

/// Pull a key size out of a DKIM reason comment, e.g. `(2048-bit key)`.
fn auth_key_bits(clause: &str) -> Option<u32> {
    let idx = clause.to_ascii_lowercase().find("-bit")?;
    let digits: String = clause[..idx]
        .chars()
        .rev()
        .take_while(|c| c.is_ascii_digit())
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    digits.parse().ok()
}

/// Split an Authentication-Results value on `;` at the top level only — a
/// `;` inside a `(...)` reason (e.g. `(2048-bit key; secure)`) is part of the
/// same clause, not a separator.
fn auth_clauses(raw: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut in_quote = false;
    let mut start = 0usize;
    for (i, c) in raw.char_indices() {
        match c {
            '"' => in_quote = !in_quote,
            '(' if !in_quote => depth += 1,
            ')' if !in_quote => depth = (depth - 1).max(0),
            ';' if !in_quote && depth == 0 => {
                out.push(&raw[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(&raw[start..]);
    out
}

/// Parse a single `method=result [reason] [prop=value ...]` clause. Returns
/// `None` when the clause is not a recognisable auth method observation.
fn parse_auth_clause(clause: &str) -> Option<(String, AuthMethod)> {
    let clause = clause.trim();
    let eq = clause.find('=')?;
    let method = clause[..eq].trim().to_ascii_lowercase();
    if method.is_empty()
        || !method
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-')
    {
        return None;
    }
    let rest = clause[eq + 1..].trim();
    let result: String = rest
        .split(|c: char| c.is_whitespace() || c == '(')
        .next()
        .unwrap_or("")
        .trim()
        .trim_end_matches(';')
        .to_ascii_lowercase();
    if result.is_empty() {
        return None;
    }

    let domain = match method.as_str() {
        "spf" => auth_prop(rest, "smtp.mailfrom").or_else(|| auth_prop(rest, "smtp.helo")),
        "dkim" => auth_prop(rest, "header.d").or_else(|| {
            auth_prop(rest, "header.i").map(|v| v.trim_start_matches('@').to_string())
        }),
        "dmarc" => auth_prop(rest, "header.from").or_else(|| auth_prop(rest, "header.d")),
        _ => None,
    };
    let key_bits = if method == "dkim" {
        auth_key_bits(rest)
    } else {
        None
    };

    Some((
        method,
        AuthMethod {
            result,
            domain,
            key_bits,
        },
    ))
}

/// Turn every `Authentication-Results` value into the JMAP `authResults`
/// object. Absent or malformed input yields `Value::Null` — never a fake pass.
fn parse_authentication_results(raw_values: &[String]) -> Value {
    let mut best: HashMap<String, AuthMethod> = HashMap::new();
    for raw in raw_values {
        for clause in auth_clauses(raw) {
            if let Some((method, m)) = parse_auth_clause(clause) {
                if !matches!(method.as_str(), "spf" | "dkim" | "dmarc") {
                    continue;
                }
                let replace = match best.get(&method) {
                    Some(existing) => auth_result_rank(&m.result) < auth_result_rank(&existing.result),
                    None => true,
                };
                if replace {
                    best.insert(method, m);
                }
            }
        }
    }
    if best.is_empty() {
        return Value::Null;
    }
    let mut obj = serde_json::Map::new();
    for method in ["spf", "dkim", "dmarc"] {
        if let Some(m) = best.get(method) {
            let mut j = serde_json::Map::new();
            j.insert("result".into(), json!(m.result));
            if let Some(d) = &m.domain {
                j.insert("domain".into(), json!(d));
            }
            if let Some(k) = m.key_bits {
                j.insert("keyBits".into(), json!(k));
            }
            obj.insert(method.into(), Value::Object(j));
        }
    }
    Value::Object(obj)
}

/// Real attachments with a `blobId` (`<folder>:<uid>:<index>`) the download
/// route resolves back to the MIME part. Sizes and types come from the
/// parsed message, never guessed.
fn attachments_to_json(parsed: &mail_parser::Message<'_>, folder: &str, uid: u32) -> Value {
    let mut list = Vec::new();
    for (i, part) in parsed.attachments().enumerate() {
        let name = part.attachment_name().unwrap_or("attachment").to_string();
        let ctype = part
            .content_type()
            .map(|ct| {
                let sub = ct.c_subtype.as_deref().unwrap_or("octet-stream");
                format!("{}/{}", ct.c_type, sub)
            })
            .unwrap_or_else(|| "application/octet-stream".to_string());
        list.push(json!({
            "blobId": format!("{folder}:{uid}:{i}"),
            "type": ctype,
            "name": name,
            "size": part.len(),
        }));
    }
    Value::Array(list)
}

fn parse_rfc822_to_jmap(raw: &[u8], folder: &str, uid: u32, flags: &[String], include_body: bool) -> Option<Value> {
    let parsed = match MessageParser::default().parse(raw) {
        Some(m) => m,
        None => return None,
    };

    let id = format!("{}:{}", folder, uid);
    let subject = parsed.subject().map(|s| s.to_string()).unwrap_or_default();

    // Date -> receivedAt ISO 8601 UTC
    let date_opt = parsed.date();
    let received_at = match date_opt {
        Some(dt) => mail_parser_date_to_rfc3339(dt),
        None => Utc::now().to_rfc3339(),
    };

    // From / To / Cc
    let from = address_list_to_json(parsed.from());
    let to = address_list_to_json(parsed.to());
    let cc = address_list_to_json(parsed.cc());

    // Body: text/html parts via mail-parser convenience methods
    let text_body_opt = parsed.body_text(0);
    let html_body_opt = parsed.body_html(0);
    let text_body = text_body_opt.map(|t| t.to_string()).unwrap_or_default();
    let html_body = html_body_opt.map(|h| h.to_string()).unwrap_or_default();

    let mut body_values = serde_json::Map::new();
    if !text_body.is_empty() {
        body_values.insert("text".to_string(), json!({ "value": text_body, "isTruncated": false }));
    }
    if !html_body.is_empty() {
        body_values.insert("html".to_string(), json!({ "value": html_body, "isTruncated": false }));
    }

    let preview = text_body.chars().take(200).collect::<String>().trim().to_string();

    // Real attachment list. Each blobId encodes (folder, uid, absolute part id)
    // so the download endpoint can re-fetch the message and extract the part.
    let mut attachments = Vec::new();
    for part_id in &parsed.attachments {
        let Some(part) = parsed.part(*part_id) else { continue };
        let name = part
            .attachment_name()
            .map(|s| s.to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("attachment-{part_id}"));
        let ctype = part
            .content_type()
            .map(|ct| match ct.subtype() {
                Some(sub) => format!("{}/{}", ct.ctype(), sub),
                None => ct.ctype().to_string(),
            })
            .unwrap_or_else(|| "application/octet-stream".to_string());
        let size = part_body_bytes(part).map(|b| b.len()).unwrap_or(0);
        let blob = message_blob_id(folder, uid, *part_id);
        attachments.push(json!({
            "blobId": blob,
            "type": ctype,
            "name": name,
            "size": size,
            "disposition": "attachment",
        }));
    }
    let has_attachment = !attachments.is_empty();
    let attachments_value = Value::Array(attachments);

    // SPF/DKIM/DMARC come from the message's own Authentication-Results
    // header(s) stamped inbound by Rspamd. No header → null → honest "none".
    let auth_raw: Vec<String> = parsed
        .headers_raw()
        .filter(|(name, _)| name.eq_ignore_ascii_case("Authentication-Results"))
        .map(|(_, value)| value.to_string())
        .collect();
    let auth_results = parse_authentication_results(&auth_raw);

    // mailboxIds — the folder the message belongs to
    let mut mailbox_ids = serde_json::Map::new();
    mailbox_ids.insert(folder.to_string(), json!(true));

    let mut email = json!({
        "id": id,
        "threadId": id,
        "subject": subject,
        "from": from,
        "to": to,
        "cc": cc,
        "receivedAt": received_at,
        "keywords": keywords_from_flags(flags),
        "mailboxIds": Value::Object(mailbox_ids),
        "preview": preview,
        "hasAttachment": has_attachment,
        "attachments": attachments_value,
        "authResults": auth_results,
    });
    if include_body {
        // Only when the caller asked for bodies (thread/open view). List
        // mode omits these instead of duplicating text+html per row.
        email["bodyValues"] = Value::Object(body_values);
        email["textBody"] = if !text_body.is_empty() {
            json!([{ "partId": "text", "type": "text/plain" }])
        } else {
            json!([])
        };
        email["htmlBody"] = if !html_body.is_empty() {
            json!([{ "partId": "html", "type": "text/html" }])
        } else {
            json!([])
        };
    }
    Some(email)
}

/// Decoded bytes of a MIME part, whichever variant the parser produced.
fn part_body_bytes(part: &mail_parser::MessagePart<'_>) -> Option<Vec<u8>> {
    match &part.body {
        PartType::Binary(b) | PartType::InlineBinary(b) => Some(b.to_vec()),
        PartType::Text(t) | PartType::Html(t) => Some(t.as_bytes().to_vec()),
        _ => None,
    }
}

fn b64url_encode(bytes: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

fn b64url_decode(s: &str) -> Option<Vec<u8>> {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(s).ok()
}

/// Attachment blob id for a part already stored in IMAP: `m~<folder>\0<uid>\0<part>`.
fn message_blob_id(folder: &str, uid: u32, part_id: usize) -> String {
    let raw = format!("{folder}\u{0}{uid}\u{0}{part_id}");
    format!("m~{}", b64url_encode(raw.as_bytes()))
}

/// Blob id for content uploaded by the composer: `u~<bytes>`. Stateless by
/// design — the bytes travel with the id into Email/set create, so no server
/// disk is used and no upload can leak between accounts.
fn upload_blob_id(bytes: &[u8]) -> String {
    format!("u~{}", b64url_encode(bytes))
}

fn decode_upload_blob(blob: &str) -> Option<Vec<u8>> {
    blob.strip_prefix("u~").and_then(b64url_decode)
}

fn decode_message_blob(blob: &str) -> Option<(String, u32, usize)> {
    let raw = b64url_decode(blob.strip_prefix("m~")?)?;
    let text = String::from_utf8(raw).ok()?;
    let mut parts = text.split('\u{0}');
    let folder = parts.next()?.to_string();
    let uid: u32 = parts.next()?.parse().ok()?;
    let part: usize = parts.next()?.parse().ok()?;
    Some((folder, uid, part))
}

fn sanitize_header(s: &str) -> String {
    s.chars().filter(|c| *c != '\r' && *c != '\n').collect()
}

fn addr_list_from_value(arr: Option<&Value>) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if let Some(Value::Array(list)) = arr {
        for item in list.iter() {
            if let Some(email) = item.get("email").and_then(|v| v.as_str()) {
                let email = email.to_string();
                let name = item.get("name").and_then(|v| v.as_str()).map(|s| s.to_string()).unwrap_or_default();
                out.push((name, email));
            }
        }
    }
    out
}


/// Domain part of an address for the Message-ID right-hand side. A bare
/// `<uuid>` Message-ID (no @domain) is a classic spam-filter signal
/// (SpamAssassin MSGID_NO_HOST / Rspamd MID_RHS_NOT_FQDN), so every
/// generated message carries `<uuid@sender-domain>`.
fn message_id_domain(from_email: &str) -> String {
    let domain = from_email
        .rsplit('@')
        .next()
        .unwrap_or("")
        .trim()
        .trim_end_matches('>')
        .to_ascii_lowercase();
    let valid = domain.contains('.')
        && domain.len() <= 253
        && domain
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-');
    if valid {
        domain
    } else {
        "affinmail.local".to_string()
    }
}

/// Quoted-printable encode (RFC 2045) with 76-column soft breaks. Text
/// attachments sent base64 look like obfuscated payloads to spam filters
/// and hide their content from scanners; 7bit/QP keeps them readable.
fn quoted_printable_encode(data: &[u8]) -> String {
    let mut out = String::new();
    let mut col = 0usize;
    let push = |out: &mut String, col: &mut usize, token: &str| {
        if *col + token.len() > 75 {
            out.push_str("=\r\n");
            *col = 0;
        }
        out.push_str(token);
        *col += token.len();
    };
    let mut i = 0usize;
    while i < data.len() {
        let b = data[i];
        if b == b'\r' && data.get(i + 1) == Some(&b'\n') {
            out.push_str("\r\n");
            col = 0;
            i += 2;
            continue;
        }
        if b == b'\n' {
            out.push_str("\r\n");
            col = 0;
            i += 1;
            continue;
        }
        // Trailing space/tab before a line break must be encoded.
        let at_line_end = matches!(data.get(i + 1), None | Some(b'\n') | Some(b'\r'));
        if (33..=60).contains(&b) || (62..=126).contains(&b) || ((b == b' ' || b == b'\t') && !at_line_end) {
            push(&mut out, &mut col, &(b as char).to_string());
        } else {
            push(&mut out, &mut col, &format!("={b:02X}"));
        }
        i += 1;
    }
    out
}

/// True when the bytes are clean 7bit text: printable ASCII plus tab/CR/LF,
/// no line over 76 chars (longer lines go quoted-printable with soft
/// breaks), no trailing whitespace on a line.
fn is_7bit_text(data: &[u8]) -> bool {
    if data.iter().any(|&b| !(b == b'\t' || b == b'\r' || b == b'\n' || (32..=126).contains(&b))) {
        return false;
    }
    data.split(|&b| b == b'\n').all(|line| {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        line.len() <= 76 && !line.ends_with(b" ") && !line.ends_with(b"\t")
    })
}

/// (Content-Transfer-Encoding, encoded body) for one attachment. Text
/// attachments go 7bit or quoted-printable; everything else base64.
fn attachment_encoding(ctype: &str, data: &[u8]) -> (&'static str, String) {
    let is_text = ctype.to_ascii_lowercase().starts_with("text/");
    if is_text && is_7bit_text(data) {
        // Normalise to CRLF line endings for the wire.
        let text = String::from_utf8_lossy(data).replace("\r\n", "\n").replace('\n', "\r\n");
        return ("7bit", text);
    }
    if is_text && std::str::from_utf8(data).is_ok() && !data.contains(&0) {
        return ("quoted-printable", quoted_printable_encode(data));
    }
    let b64 = base64::engine::general_purpose::STANDARD.encode(data);
    let mut wrapped = String::new();
    for chunk in b64.as_bytes().chunks(76) {
        wrapped.push_str(std::str::from_utf8(chunk).unwrap_or(""));
        wrapped.push_str("\r\n");
    }
    ("base64", wrapped)
}

fn build_rfc822_from_jmap(obj: &Value, from_email: &str) -> Vec<u8> {
    let from_addrs = addr_list_from_value(obj.get("from"));
    let (from_name, from_addr) = from_addrs.first().map(|a| a.clone()).unwrap_or((from_email.to_string(), from_email.to_string()));
    let to_addrs = addr_list_from_value(obj.get("to"));
    let cc_addrs = addr_list_from_value(obj.get("cc"));
    let subject = obj.get("subject").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let body_val = obj.get("bodyValues").cloned().unwrap_or(Value::Null);
    let text_part = obj.get("textBody").and_then(|v| v.as_array()).and_then(|a| a.first());
    let text = text_part
        .and_then(|p| p.get("partId"))
        .and_then(|v| v.as_str())
        .and_then(|pid| body_val.get(pid))
        .and_then(|b| b.get("value").and_then(|v| v.as_str()))
        .unwrap_or("");
    // HTML body (optional). When present, the text part becomes the plain
    // alternative and the message is multipart/alternative.
    let html_part = obj.get("htmlBody").and_then(|v| v.as_array()).and_then(|a| a.first());
    let html = html_part
        .and_then(|p| p.get("partId"))
        .and_then(|v| v.as_str())
        .and_then(|pid| body_val.get(pid))
        .and_then(|b| b.get("value").and_then(|v| v.as_str()));

    // Attachments: each carries a blobId. `u~` ids embed the bytes; anything
    // else is ignored (a message blob cannot be re-used as an attachment).
    struct Att { name: String, ctype: String, data: Vec<u8> }
    let mut atts: Vec<Att> = Vec::new();
    if let Some(list) = obj.get("attachments").and_then(|v| v.as_array()) {
        for att in list {
            let Some(blob) = att.get("blobId").and_then(|v| v.as_str()) else { continue };
            let Some(data) = decode_upload_blob(blob) else { continue };
            let name = sanitize_header(
                att.get("name").and_then(|v| v.as_str()).unwrap_or("attachment"),
            );
            let ctype = sanitize_header(
                att.get("type").and_then(|v| v.as_str()).unwrap_or("application/octet-stream"),
            );
            atts.push(Att { name, ctype, data });
        }
    }

    let fmt_addr = |n: &str, e: &str| -> String {
        if n.trim().is_empty() {
            e.to_string()
        } else {
            format!("{} <{}>", n, e)
        }
    };

    let mut headers = String::new();
    headers.push_str(&format!(
        "From: {}\r\n",
        sanitize_header(&fmt_addr(&from_name, &from_addr))
    ));
    if !to_addrs.is_empty() {
        let tos: Vec<String> = to_addrs.iter().map(|(n, e)| fmt_addr(n, e)).collect();
        headers.push_str(&format!("To: {}\r\n", sanitize_header(&tos.join(", "))));
    }
    if !cc_addrs.is_empty() {
        let ccs: Vec<String> = cc_addrs.iter().map(|(n, e)| fmt_addr(n, e)).collect();
        headers.push_str(&format!("Cc: {}\r\n", sanitize_header(&ccs.join(", "))));
    }
    headers.push_str(&format!("Subject: {}\r\n", sanitize_header(&subject)));
    headers.push_str(&format!("Date: {}\r\n", Utc::now().to_rfc2822()));
    headers.push_str(&format!(
        "Message-ID: <{}@{}>\r\n",
        uuid::Uuid::new_v4(),
        message_id_domain(from_email)
    ));
    headers.push_str("MIME-Version: 1.0\r\n");

    let quote_name = |n: &str| n.replace('\\', "\\\\").replace('"', "\\\"");

    if atts.is_empty() {
        // With both a text and an html body, send multipart/alternative so a
        // text-only client still gets the plain part.
        match html {
            Some(html) if !text.is_empty() && text != html => {
                let alt_boundary = format!("=_affinmail_alt_{}", uuid::Uuid::new_v4().simple());
                headers.push_str(&format!(
                    "Content-Type: multipart/alternative; boundary=\"{alt_boundary}\"\r\n\r\n"
                ));
                headers.push_str(&format!("--{alt_boundary}\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n{text}\r\n"));
                headers.push_str(&format!("--{alt_boundary}\r\nContent-Type: text/html; charset=utf-8\r\n\r\n{html}\r\n"));
                headers.push_str(&format!("--{alt_boundary}--\r\n"));
            }
            Some(html) => {
                headers.push_str("Content-Type: text/html; charset=utf-8\r\n\r\n");
                headers.push_str(html);
            }
            None => {
                headers.push_str("Content-Type: text/plain; charset=utf-8\r\n\r\n");
                headers.push_str(text);
            }
        }
        return headers.into_bytes();
    }

    // multipart/mixed carrying the body (alternative when both parts exist)
    // plus one base64 part per attachment.
    let mixed_boundary = format!("=_affinmail_{}", uuid::Uuid::new_v4().simple());
    headers.push_str(&format!(
        "Content-Type: multipart/mixed; boundary=\"{mixed_boundary}\"\r\n\r\n"
    ));

    let mut out = headers;
    out.push_str(&format!("--{mixed_boundary}\r\n"));
    match html {
        Some(html) => {
            let alt_boundary = format!("=_affinmail_alt_{}", uuid::Uuid::new_v4().simple());
            out.push_str(&format!(
                "Content-Type: multipart/alternative; boundary=\"{alt_boundary}\"\r\n\r\n"
            ));
            out.push_str(&format!("--{alt_boundary}\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n{text}\r\n"));
            out.push_str(&format!("--{alt_boundary}\r\nContent-Type: text/html; charset=utf-8\r\n\r\n{html}\r\n"));
            out.push_str(&format!("--{alt_boundary}--\r\n"));
        }
        None => {
            out.push_str("Content-Type: text/plain; charset=utf-8\r\n\r\n");
            out.push_str(text);
            out.push_str("\r\n");
        }
    }

    for att in &atts {
        let (encoding, body) = attachment_encoding(&att.ctype, &att.data);
        out.push_str(&format!("--{mixed_boundary}\r\n"));
        out.push_str(&format!(
            "Content-Type: {}\r\nContent-Transfer-Encoding: {}\r\nContent-Disposition: attachment; filename=\"{}\"\r\n\r\n",
            att.ctype,
            encoding,
            quote_name(&att.name),
        ));
        out.push_str(&body);
        if !body.ends_with("\r\n") {
            out.push_str("\r\n");
        }
    }
    out.push_str(&format!("--{mixed_boundary}--\r\n"));
    out.into_bytes()
}

async fn email_set(email: &str, password: &str, args: &Value) -> Value {
    let create = args.get("create").cloned().unwrap_or(Value::Null);
    let update = args.get("update").cloned().unwrap_or(Value::Null);
    let destroy = args.get("destroy").cloned().unwrap_or(Value::Null);

    let mut created = serde_json::Map::new();
    let mut not_created = serde_json::Map::new();
    if let Value::Object(map) = &create {
        for (name, obj) in map {
            let folder = if let Some(Value::Object(mbox)) = obj.get("mailboxIds") {
                if let Some(f) = mbox.keys().next() {
                    f.clone()
                } else { "Drafts".to_string() }
            } else { "Drafts".to_string() };
            let bytes = build_rfc822_from_jmap(obj, email);
            match mail_imap::append_message(email.to_string(), password.to_string(), folder.clone(), bytes).await {
                Ok(new_uid) => {
                    // M7: use the UID returned by append (Message-ID search),
                    // not max(uid_search(ALL)) which is racy.
                    let id = format!("{}:{}", folder, new_uid);
                    created.insert(name.clone(), json!({ "id": id, "threadId": id }));
                }
                Err(e) => {
                    not_created.insert(name.clone(), json!({ "type": "serverFail", "description": format!("append failed: {e}") }));
                }
            }
        }
    }

    // update
    let mut updated = serde_json::Map::new();
    let mut not_updated = serde_json::Map::new();
    if let Value::Object(map) = &update {
        for (id, patch) in map {
            let (folder, uid_str) = match id.split_once(':') {
                Some(p) => p,
                None => { not_updated.insert(id.clone(), json!({ "type": "serverFail", "description": "bad id" })); continue; }
            };
            let uid: u32 = match uid_str.parse() {
                Ok(u) => u,
                Err(_) => { not_updated.insert(id.clone(), json!({ "type": "serverFail", "description": "bad uid" })); continue; }
            };
            let mut handled = false;

            if let Some(patch_obj) = patch.as_object() {
                // H4: a move is expressed as mailboxIds/<target>: true plus
                // mailboxIds/<source>: null. Only the key whose value is true
                // is a target; null keys are removals and must not drive a
                // move. Resolve the target once so the move runs exactly once.
                let move_target = patch_obj.iter().find_map(|(k, v)| {
                    k.strip_prefix("mailboxIds/")
                        .filter(|_| v.as_bool() == Some(true))
                        .map(|f| f.to_string())
                });
                let has_mailbox_patch = patch_obj.keys().any(|k| k.starts_with("mailboxIds/"));

                // keywords changes
                for (k, v) in patch_obj {
                    if let Some(property) = k.strip_prefix("keywords/") {
                        let imap_flag = match property {
                            "$seen" => Some("\\Seen".to_string()),
                            "$flagged" => Some("\\Flagged".to_string()),
                            "$draft" => Some("\\Draft".to_string()),
                            "$answered" => Some("\\Answered".to_string()),
                            // Custom keywords (webmail snooze/important) are
                            // stored as IMAP keywords so they survive reload.
                            other if !other.is_empty() => Some(other.to_string()),
                            _ => None,
                        };
                        if let Some(flag) = imap_flag {
                            // H3: the property name carries the flag; the
                            // boolean/null value carries add (true) vs
                            // remove (null/false).
                            let add = v.as_bool().unwrap_or(false);
                            let res = mail_imap::set_flag(
                                email.to_string(), password.to_string(), folder.to_string(), uid,
                                flag, add,
                            ).await;
                            if res.is_err() {
                                not_updated.insert(id.clone(), json!({ "type": "serverFail", "description": "set flag failed" }));
                            }
                            handled = true;
                        }
                    }
                }

                // mailboxIds change = move
                if has_mailbox_patch {
                    if let Some(target_folder) = move_target {
                        if target_folder != folder {
                            // fetch RFC822 from source
                            let rfc822 = mail_imap::fetch_message(
                                email.to_string(), password.to_string(), folder.to_string(), uid
                            ).await;
                            if let Ok(msg) = rfc822 {
                                // Append FIRST; delete the source only when the
                                // append succeeded (GLM review, 2026-11-28:
                                // ignoring the append result deleted mail
                                // permanently when the append failed).
                                match mail_imap::append_message(
                                    email.to_string(), password.to_string(), target_folder.to_string(), msg
                                ).await {
                                    Ok(_) => {
                                        let _ = mail_imap::delete_message(
                                            email.to_string(), password.to_string(), folder.to_string(), uid
                                        ).await;
                                    }
                                    Err(_) => {
                                        not_updated.insert(id.clone(), json!({ "type": "serverFail", "description": "move: append failed" }));
                                    }
                                }
                            } else {
                                not_updated.insert(id.clone(), json!({ "type": "serverFail", "description": "move: fetch failed" }));
                            }
                        }
                    }
                    handled = true;
                }
            }
            if !handled {
                not_updated.insert(id.clone(), json!({ "type": "serverFail", "description": "unsupported update" }));
            }
            // An id must never appear in both maps (RFC 8620 s5.3; GLM review).
            if !not_updated.contains_key(id.as_str()) {
                updated.insert(id.clone(), json!(null));
            }
        }
    }

    // destroy
    let mut destroyed = Vec::new();
    let mut not_destroyed = serde_json::Map::new();
    if let Some(ids) = destroy.as_array() {
        for id in ids.iter() {
            if let Some(s) = id.as_str() {
                let (folder, uid_str) = match s.split_once(':') {
                    Some(p) => p,
                    None => { not_destroyed.insert(s.to_string(), json!({ "type": "serverFail", "description": "bad id" })); continue; }
                };
                let uid: u32 = match uid_str.parse() {
                    Ok(u) => u,
                    Err(_) => { not_destroyed.insert(s.to_string(), json!({ "type": "serverFail", "description": "bad uid" })); continue; }
                };
                let res = mail_imap::delete_message(
                    email.to_string(), password.to_string(), folder.to_string(), uid
                ).await;
                if res.is_err() {
                    not_destroyed.insert(s.to_string(), json!({ "type": "serverFail", "description": "delete failed" }));
                } else {
                    destroyed.push(s.to_string());
                }
            }
        }
    }

    json!({
        "accountId": email,
        "created": Value::Object(created),
        "notCreated": Value::Object(not_created),
        "updated": Value::Object(updated),
        "notUpdated": Value::Object(not_updated),
        "destroyed": destroyed,
        "notDestroyed": Value::Object(not_destroyed),
    })
}

/// The folder the submission should land in, read from the JMAP
/// `onSuccessUpdateEmail` patch the webmail sends (it names the real Sent
/// mailbox id). Only the key whose value is `true` is a target; `null` keys
/// are removals.
fn submission_target(args: &Value) -> Option<String> {
    let patch = args.get("onSuccessUpdateEmail")?.as_object()?;
    for value in patch.values() {
        if let Some(obj) = value.as_object() {
            for (key, v) in obj {
                if let Some(folder) = key.strip_prefix("mailboxIds/") {
                    if v.as_bool() == Some(true) {
                        return Some(folder.to_string());
                    }
                }
            }
        }
    }
    None
}

async fn email_submission_set(email: &str, password: &str, args: &Value) -> Value {
    let create = args.get("create").cloned().unwrap_or(Value::Null);
    let mut created = serde_json::Map::new();
    let mut not_created = serde_json::Map::new();

    // Prefer the Sent mailbox the client asked for; fall back to the literal.
    let sent_folder = submission_target(args).unwrap_or_else(|| "Sent".to_string());

    if let Value::Object(map) = &create {
        for (client_id, obj) in map {
            let email_id = obj.get("emailId").and_then(|v| v.as_str()).unwrap_or("");
            let envelope = obj.get("envelope");
            let from = envelope.and_then(|e| e.get("mailFrom")).and_then(|v| v.get("email")).and_then(|v| v.as_str()).unwrap_or(email).to_string();
            let rcpts: Vec<String> = envelope.and_then(|e| e.get("rcptTo")).and_then(|v| v.as_array()).map(|arr| {
                arr.iter().filter_map(|r| r.get("email").and_then(|e| e.as_str()).map(|s| s.to_string())).collect::<Vec<_>>()
            }).unwrap_or_default();

            let (folder, uid_str) = match email_id.split_once(':') {
                Some(p) => p,
                None => { not_created.insert(client_id.clone(), json!({ "type": "serverFail", "description": "bad emailId" })); continue; }
            };
            let uid: u32 = match uid_str.parse() { Ok(u) => u, Err(_) => { not_created.insert(client_id.clone(), json!({ "type": "serverFail", "description": "bad uid" })); continue; } };

            let rfc822 = mail_imap::fetch_message(email.to_string(), password.to_string(), folder.to_string(), uid).await;
            if let Err(e) = rfc822 {
                not_created.insert(client_id.clone(), json!({ "type": "serverFail", "description": format!("draft fetch failed: {e}") }));
                continue;
            }
            let rfc822 = rfc822.unwrap();

            // Land exactly one copy in Sent BEFORE handing the message to SMTP.
            // If the send then fails, remove that copy and keep the draft, so a
            // successful send always has a Sent copy and a failed send leaves no
            // phantom one. A suspended domain's mail is held here with a reason.
            let sent_uid = match mail_imap::append_message(
                email.to_string(), password.to_string(), sent_folder.clone(), rfc822.clone(),
            ).await {
                Ok(u) => u,
                Err(e) => {
                    not_created.insert(client_id.clone(), json!({ "type": "serverFail", "description": format!("Sent copy failed: {e}") }));
                    continue;
                }
            };

            let to = if rcpts.is_empty() { vec![email.to_string()] } else { rcpts.clone() };
            if let Err(e) = mail_imap::send_message(email.to_string(), password.to_string(), from.to_string(), to, rfc822.clone()).await {
                if sent_uid > 0 {
                    let _ = mail_imap::delete_message(
                        email.to_string(), password.to_string(), sent_folder.clone(), sent_uid,
                    ).await;
                }
                not_created.insert(client_id.clone(), json!({ "type": "serverFail", "description": format!("send failed: {e}") }));
                continue;
            }

            // Sent copy landed and the message went out: remove the draft.
            let _ = mail_imap::delete_message(email.to_string(), password.to_string(), folder.to_string(), uid).await;

            created.insert(client_id.clone(), json!({ "id": client_id, "emailId": email_id, "threadId": email_id }));
        }
    }

    json!({
        "accountId": email,
        "created": Value::Object(created),
        "notCreated": Value::Object(not_created),
        "updated": Value::Object(serde_json::Map::new()),
        "notUpdated": Value::Object(serde_json::Map::new()),
        "destroyed": Vec::<String>::new(),
        "notDestroyed": Value::Object(serde_json::Map::new()),
    })
}

async fn quota_get(email: &str, password: &str, _args: &Value) -> Value {
    let quota_mb = mailbox_quota_mb(email).await;
    let hard_limit = if quota_mb > 0 { quota_mb * 1024 * 1024 } else { 0 };
    // One pooled checkout for every folder (was a LOGIN per folder, which
    // made Quota/get the slowest call in the first webmail load).
    // Single source of truth for storage: mail_users.quota_used_bytes
    // (maildir size, synced here), the same number the admin and
    // workspace panels show. IMAP message-size sum is only a fallback
    // when the database has no measurement yet.
    let mut used: u64 = 0;
    if let Ok(client) = provision_db::connect_db().await {
        let _ = provision_db::sync_mailbox_usage(&client).await;
        if let Ok(Some(row)) = client
            .query_opt(
                "SELECT (case when quota_used_bytes > 0 then quota_used_bytes else quota_used_mb * 1048576 end)::bigint FROM mail_users WHERE lower(email) = lower($1)",
                &[&email],
            )
            .await
        {
            used = row.get::<_, i64>(0).max(0) as u64;
        }
    }
    if used == 0 {
        used = mail_imap::total_size_all(email.to_string(), password.to_string())
            .await
            .unwrap_or(0);
    }
    let limit = if hard_limit > 0 { hard_limit as i64 } else { 0 };
    let free = if hard_limit > 0 { (hard_limit as u64).saturating_sub(used) as i64 } else { 0 };
    json!({
        "accountId": email,
        "list": [{
            "id": "quota",
            "accountId": email,
            "name": "mailbox",
            "resourceType": "octets",
            "used": used as i64,
            "hardLimit": if hard_limit > 0 { json!(hard_limit as i64) } else { Value::Null },
            "limit": limit,
            "free": free,
            "scope": "account",
            "types": ["Email"],
        }],
    })
}

async fn mailbox_quota_mb(email: &str) -> i64 {
    let client = match provision_db::connect_db().await {
        Ok(c) => c,
        Err(_) => return 0,
    };
    let row = client
        .query_opt("SELECT quota_mb FROM mail_users WHERE email = $1", &[&email])
        .await
        .ok()
        .flatten();
    match row {
        Some(r) => r.try_get::<_, i32>(0).ok().unwrap_or(0).max(0) as i64,
        None => 0,
    }
}

// ---------------------------------------------------------------------------
// JMAP Calendars + Contacts (RFC 8984 / JSContact shapes), PostgreSQL backed.
// The webmail (webmail/src/lib/collab.ts) is the spec: these methods answer the
// exact shapes it sends and reads. Objects are stored verbatim as JSONB; the
// account's default calendar + address book are auto-created on first access.
// ---------------------------------------------------------------------------

/// CREATE TABLE IF NOT EXISTS for the four collab tables. Idempotent, and the
/// same statements as sql/007_jmap_collab.sql — kept here so a fresh (or test)
/// database is usable without running the migration first.
const COLLAB_SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS calendars (
    account_email TEXT NOT NULL,
    id            TEXT NOT NULL,
    name          TEXT NOT NULL DEFAULT 'Calendar',
    color         TEXT,
    is_default    BOOLEAN NOT NULL DEFAULT FALSE,
    object        JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at    TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (account_email, id)
);
CREATE TABLE IF NOT EXISTS calendar_events (
    account_email TEXT NOT NULL,
    id            TEXT NOT NULL,
    calendar_id   TEXT,
    object        JSONB NOT NULL,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at    TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (account_email, id)
);
CREATE TABLE IF NOT EXISTS address_books (
    account_email TEXT NOT NULL,
    id            TEXT NOT NULL,
    name          TEXT NOT NULL DEFAULT 'Contacts',
    is_default    BOOLEAN NOT NULL DEFAULT FALSE,
    object        JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at    TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (account_email, id)
);
CREATE TABLE IF NOT EXISTS contacts (
    account_email   TEXT NOT NULL,
    id              TEXT NOT NULL,
    address_book_id TEXT,
    object          JSONB NOT NULL,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at      TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (account_email, id)
);
CREATE TABLE IF NOT EXISTS vacation_responses (
    account_email TEXT NOT NULL,
    is_enabled    BOOLEAN NOT NULL DEFAULT FALSE,
    subject       TEXT NOT NULL DEFAULT '',
    text_body     TEXT NOT NULL DEFAULT '',
    html_body     TEXT NOT NULL DEFAULT '',
    from_date     TEXT,
    to_date       TEXT,
    updated_at    TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (account_email)
);
CREATE TABLE IF NOT EXISTS sieve_scripts (
    id            UUID NOT NULL PRIMARY KEY DEFAULT gen_random_uuid(),
    account_email TEXT NOT NULL,
    name          TEXT NOT NULL DEFAULT '',
    blob_id       TEXT NOT NULL,
    is_active     BOOLEAN NOT NULL DEFAULT FALSE,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at    TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
CREATE INDEX IF NOT EXISTS idx_calendars_account ON calendars(account_email);
CREATE INDEX IF NOT EXISTS idx_calendars_updated ON calendars(account_email, updated_at);
CREATE INDEX IF NOT EXISTS idx_calendar_events_account ON calendar_events(account_email);
CREATE INDEX IF NOT EXISTS idx_calendar_events_calendar ON calendar_events(account_email, calendar_id);
CREATE INDEX IF NOT EXISTS idx_calendar_events_updated ON calendar_events(account_email, updated_at);
CREATE INDEX IF NOT EXISTS idx_address_books_account ON address_books(account_email);
CREATE INDEX IF NOT EXISTS idx_address_books_updated ON address_books(account_email, updated_at);
CREATE INDEX IF NOT EXISTS idx_contacts_account ON contacts(account_email);
CREATE INDEX IF NOT EXISTS idx_contacts_book ON contacts(account_email, address_book_id);
CREATE INDEX IF NOT EXISTS idx_contacts_updated ON contacts(account_email, updated_at);
CREATE INDEX IF NOT EXISTS idx_vacation_responses_account ON vacation_responses(account_email);
CREATE INDEX IF NOT EXISTS idx_sieve_scripts_account ON sieve_scripts(account_email);
CREATE UNIQUE INDEX IF NOT EXISTS idx_sieve_scripts_one_active
    ON sieve_scripts(account_email) WHERE is_active = TRUE;
"#;

/// Ensure the collab tables exist. Public so integration tests can prepare a
/// scratch database without applying migrations by hand.
pub async fn ensure_collab_schema(client: &Client) -> Result<(), tokio_postgres::Error> {
    // CREATE TABLE IF NOT EXISTS still races on pg_type when several first
    // requests (or parallel tests) run it at once, so serialise on an advisory
    // transaction lock.
    client.batch_execute("BEGIN").await?;
    client
        .batch_execute("SELECT pg_advisory_xact_lock(7146202301)")
        .await?;
    match client.batch_execute(COLLAB_SCHEMA_SQL).await {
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

/// Dispatch one calendars/contacts method against an already-open client.
/// Public: integration tests call it directly (the HTTP path needs IMAP auth).
pub async fn dispatch_collab(client: &Client, account: &str, name: &str, args: &Value) -> Value {
    match name {
        "Calendar/get" => calendar_get(client, account, args).await,
        "CalendarEvent/query" => calendar_event_query(client, account, args).await,
        "CalendarEvent/get" => calendar_event_get(client, account, args).await,
        "CalendarEvent/set" => calendar_event_set(client, account, args).await,
        "AddressBook/get" => address_book_get(client, account, args).await,
        "ContactCard/query" => contact_card_query(client, account, args).await,
        "ContactCard/get" => contact_card_get(client, account, args).await,
        "ContactCard/set" => contact_card_set(client, account, args).await,
        "VacationResponse/get" => vacation_response_get(client, account, args).await,
        "VacationResponse/set" => vacation_response_set(client, account, args).await,
        "SieveScript/get" => sieve_script_get(client, account, args).await,
        "SieveScript/set" => sieve_script_set(client, account, args).await,
        _ => json!({ "type": "unknownMethod", "description": format!("unsupported JMAP method: {name}") }),
    }
}

/// Connect, ensure the schema, then dispatch — the HTTP entry for collab methods.
async fn collab_method(account: &str, name: &str, args: &Value) -> Value {
    let client = match provision_db::connect_db().await {
        Ok(c) => c,
        Err(_) => return json!({ "type": "serverFail", "description": "database unavailable" }),
    };
    if let Err(e) = ensure_collab_schema(&client).await {
        return json!({ "type": "serverFail", "description": format!("collab schema: {e}") });
    }
    dispatch_collab(&client, account, name, args).await
}

fn first_key(value: Option<&Value>) -> Option<String> {
    value
        .and_then(|v| v.as_object())
        .and_then(|m| m.keys().next())
        .cloned()
}

/// The `ids` argument, when present (back-references resolve to this key too).
fn extract_ids(args: &Value) -> Option<Vec<String>> {
    args.get("ids").and_then(|v| v.as_array()).map(|arr| {
        arr.iter()
            .filter_map(|v| v.as_str().map(|s| s.to_string()))
            .collect()
    })
}

/// Auto-create the per-account default calendar and address book on first use.
async fn ensure_default_objects(client: &Client, account: &str) {
    let _ = client
        .execute(
            "INSERT INTO calendars (account_email, id, name, color, is_default)
             VALUES ($1, 'default', 'Calendar', '#3b82f6', TRUE)
             ON CONFLICT (account_email, id) DO NOTHING",
            &[&account],
        )
        .await;
    let _ = client
        .execute(
            "INSERT INTO address_books (account_email, id, name, is_default)
             VALUES ($1, 'default', 'Contacts', TRUE)
             ON CONFLICT (account_email, id) DO NOTHING",
            &[&account],
        )
        .await;
}

/// Opaque state token: a hash over (id, updated_at) of every row in the table,
/// so it changes on every create/update/destroy.
/// ponytail: hash of rows, no state table; add a counter if clients start
/// depending on state string ordering.
async fn collab_state(client: &Client, account: &str, table: &str) -> String {
    use std::hash::{Hash, Hasher};
    let sql = format!("SELECT id, updated_at FROM {table} WHERE account_email = $1 ORDER BY id");
    let rows = client.query(&sql, &[&account]).await.unwrap_or_default();
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    rows.len().hash(&mut hasher);
    for row in &rows {
        row.get::<_, String>("id").hash(&mut hasher);
        row.get::<_, chrono::DateTime<Utc>>("updated_at")
            .timestamp_micros()
            .hash(&mut hasher);
    }
    format!("s{:x}", hasher.finish())
}

// --------------------------- Calendars -------------------------------------

pub async fn calendar_get(client: &Client, account: &str, args: &Value) -> Value {
    ensure_default_objects(client, account).await;
    let ids = extract_ids(args);
    let rows = client
        .query(
            "SELECT id, name, color, is_default, object FROM calendars
             WHERE account_email = $1 ORDER BY is_default DESC, name",
            &[&account],
        )
        .await
        .unwrap_or_default();

    let mut list = Vec::new();
    for row in rows {
        let id: String = row.get("id");
        if let Some(wanted) = &ids {
            if !wanted.contains(&id) {
                continue;
            }
        }
        let mut obj = row
            .get::<_, Value>("object")
            .as_object()
            .cloned()
            .unwrap_or_default();
        obj.insert("id".to_string(), json!(id));
        obj.insert("accountId".to_string(), json!(account));
        obj.insert("name".to_string(), json!(row.get::<_, String>("name")));
        obj.insert(
            "isDefault".to_string(),
            json!(row.get::<_, bool>("is_default")),
        );
        if let Some(color) = row.get::<_, Option<String>>("color") {
            obj.insert("color".to_string(), json!(color));
        }
        obj.insert(
            "myRights".to_string(),
            json!({ "mayReadItems": true, "mayWriteAll": true }),
        );
        list.push(Value::Object(obj));
    }

    json!({
        "accountId": account,
        "state": collab_state(client, account, "calendars").await,
        "list": list,
        "notFound": [],
    })
}

pub async fn address_book_get(client: &Client, account: &str, args: &Value) -> Value {
    ensure_default_objects(client, account).await;
    let ids = extract_ids(args);
    let rows = client
        .query(
            "SELECT id, name, is_default, object FROM address_books
             WHERE account_email = $1 ORDER BY is_default DESC, name",
            &[&account],
        )
        .await
        .unwrap_or_default();

    let mut list = Vec::new();
    for row in rows {
        let id: String = row.get("id");
        if let Some(wanted) = &ids {
            if !wanted.contains(&id) {
                continue;
            }
        }
        let mut obj = row
            .get::<_, Value>("object")
            .as_object()
            .cloned()
            .unwrap_or_default();
        obj.insert("id".to_string(), json!(id));
        obj.insert("accountId".to_string(), json!(account));
        obj.insert("name".to_string(), json!(row.get::<_, String>("name")));
        obj.insert(
            "isDefault".to_string(),
            json!(row.get::<_, bool>("is_default")),
        );
        obj.insert(
            "myRights".to_string(),
            json!({ "mayReadItems": true, "mayWriteAll": true }),
        );
        list.push(Value::Object(obj));
    }

    json!({
        "accountId": account,
        "state": collab_state(client, account, "address_books").await,
        "list": list,
        "notFound": [],
    })
}

// ------------------------- Calendar events ---------------------------------

fn event_start(obj: &Value) -> String {
    obj.get("start")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string()
}

fn event_matches(obj: &Value, filter: Option<&Value>) -> bool {
    let Some(filter) = filter else {
        return true;
    };
    if let Some(text) = filter.get("text").and_then(|v| v.as_str()) {
        let needle = text.to_lowercase();
        let mut hay = String::new();
        for key in ["title", "description"] {
            if let Some(v) = obj.get(key).and_then(|v| v.as_str()) {
                hay.push_str(&v.to_lowercase());
                hay.push(' ');
            }
        }
        if let Some(name) = obj
            .get("locations")
            .and_then(|v| v.as_object())
            .and_then(|m| m.values().next())
            .and_then(|l| l.get("name"))
            .and_then(|v| v.as_str())
        {
            hay.push_str(&name.to_lowercase());
        }
        if !hay.contains(&needle) {
            return false;
        }
    }
    if let Some(cal) = filter.get("inCalendars") {
        let wanted: Vec<String> = match cal {
            Value::String(s) => vec![s.clone()],
            Value::Array(a) => a
                .iter()
                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                .collect(),
            _ => Vec::new(),
        };
        if !wanted.is_empty() {
            let has = obj
                .get("calendarIds")
                .and_then(|v| v.as_object())
                .map(|m| m.keys().any(|k| wanted.contains(k)))
                .unwrap_or(false);
            if !has {
                return false;
            }
        }
    }
    // Date filters compare the ISO-ish start string directly.
    let start = event_start(obj);
    if let Some(after) = filter.get("after").and_then(|v| v.as_str()) {
        if !start.is_empty() && start.as_str() < after {
            return false;
        }
    }
    if let Some(before) = filter.get("before").and_then(|v| v.as_str()) {
        if !start.is_empty() && start.as_str() > before {
            return false;
        }
    }
    true
}

pub async fn calendar_event_query(client: &Client, account: &str, args: &Value) -> Value {
    ensure_default_objects(client, account).await;
    let filter = args.get("filter");
    let rows = client
        .query(
            "SELECT id, object FROM calendar_events WHERE account_email = $1",
            &[&account],
        )
        .await
        .unwrap_or_default();

    let mut matched: Vec<(String, Value)> = rows
        .iter()
        .filter_map(|row| {
            let id: String = row.get("id");
            let obj: Value = row.get("object");
            if event_matches(&obj, filter) {
                Some((id, obj))
            } else {
                None
            }
        })
        .collect();
    matched.sort_by(|a, b| event_start(&a.1).cmp(&event_start(&b.1)));

    let total = matched.len();
    let position = args.get("position").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
    let limit = args
        .get("limit")
        .and_then(|v| v.as_u64())
        .unwrap_or(u64::MAX) as usize;
    let ids: Vec<Value> = matched
        .into_iter()
        .skip(position)
        .take(limit)
        .map(|(id, _)| json!(id))
        .collect();

    json!({
        "accountId": account,
        "queryState": collab_state(client, account, "calendar_events").await,
        "canCalculateChanges": false,
        "position": position,
        "total": total,
        "ids": ids,
    })
}

pub async fn calendar_event_get(client: &Client, account: &str, args: &Value) -> Value {
    let ids = extract_ids(args).unwrap_or_default();
    let mut list = Vec::new();
    let mut not_found = Vec::new();
    for id in ids {
        let row = client
            .query_opt(
                "SELECT object FROM calendar_events WHERE account_email = $1 AND id = $2",
                &[&account, &id],
            )
            .await
            .ok()
            .flatten();
        match row {
            Some(r) => {
                let mut obj = r
                    .get::<_, Value>("object")
                    .as_object()
                    .cloned()
                    .unwrap_or_default();
                obj.insert("id".to_string(), json!(id));
                obj.entry("@type".to_string()).or_insert(json!("Event"));
                list.push(Value::Object(obj));
            }
            None => not_found.push(json!(id)),
        }
    }
    json!({
        "accountId": account,
        "state": collab_state(client, account, "calendar_events").await,
        "list": list,
        "notFound": not_found,
    })
}

fn apply_patch(obj: &mut Value, patch: &Value) {
    let (Some(target), Some(patch_obj)) = (obj.as_object_mut(), patch.as_object()) else {
        return;
    };
    for (key, value) in patch_obj {
        if value.is_null() {
            target.remove(key);
        } else {
            target.insert(key.clone(), value.clone());
        }
    }
}

pub async fn calendar_event_set(client: &Client, account: &str, args: &Value) -> Value {
    ensure_default_objects(client, account).await;
    let old_state = collab_state(client, account, "calendar_events").await;

    let mut created = Map::new();
    let mut not_created = Map::new();
    if let Some(Value::Object(create)) = args.get("create") {
        for (client_id, patch) in create {
            let id = Uuid::new_v4().to_string();
            let calendar_id = first_key(patch.get("calendarIds"));
            match client
                .execute(
                    "INSERT INTO calendar_events (account_email, id, calendar_id, object, updated_at)
                     VALUES ($1, $2, $3, $4, clock_timestamp())",
                    &[&account, &id, &calendar_id, &patch],
                )
                .await
            {
                Ok(_) => created.insert(client_id.clone(), json!({ "id": id })),
                Err(e) => not_created.insert(
                    client_id.clone(),
                    json!({ "type": "serverFail", "description": e.to_string() }),
                ),
            };
        }
    }

    let mut updated = Map::new();
    let mut not_updated = Map::new();
    if let Some(Value::Object(update)) = args.get("update") {
        for (id, patch) in update {
            let row = client
                .query_opt(
                    "SELECT object FROM calendar_events WHERE account_email = $1 AND id = $2",
                    &[&account, &id],
                )
                .await
                .ok()
                .flatten();
            match row {
                Some(r) => {
                    let mut obj: Value = r.get("object");
                    apply_patch(&mut obj, patch);
                    let calendar_id = first_key(obj.get("calendarIds"));
                    match client
                        .execute(
                            "UPDATE calendar_events SET object = $3, calendar_id = $4, updated_at = clock_timestamp()
                             WHERE account_email = $1 AND id = $2",
                            &[&account, &id, &obj, &calendar_id],
                        )
                        .await
                    {
                        Ok(_) => updated.insert(id.clone(), json!(null)),
                        Err(e) => not_updated.insert(
                            id.clone(),
                            json!({ "type": "serverFail", "description": e.to_string() }),
                        ),
                    };
                }
                None => {
                    not_updated.insert(id.clone(), json!({ "type": "notFound" }));
                }
            }
        }
    }

    let mut destroyed = Vec::new();
    let mut not_destroyed = Map::new();
    if let Some(Value::Array(ids)) = args.get("destroy") {
        for id_value in ids {
            if let Some(id) = id_value.as_str() {
                match client
                    .execute(
                        "DELETE FROM calendar_events WHERE account_email = $1 AND id = $2",
                        &[&account, &id],
                    )
                    .await
                {
                    Ok(0) => {
                        not_destroyed.insert(id.to_string(), json!({ "type": "notFound" }));
                    }
                    Ok(_) => destroyed.push(json!(id)),
                    Err(e) => {
                        not_destroyed.insert(
                            id.to_string(),
                            json!({ "type": "serverFail", "description": e.to_string() }),
                        );
                    }
                }
            }
        }
    }

    json!({
        "accountId": account,
        "oldState": old_state,
        "newState": collab_state(client, account, "calendar_events").await,
        "created": Value::Object(created),
        "notCreated": Value::Object(not_created),
        "updated": Value::Object(updated),
        "notUpdated": Value::Object(not_updated),
        "destroyed": destroyed,
        "notDestroyed": Value::Object(not_destroyed),
    })
}

// ------------------------------ Contacts -----------------------------------

fn contact_display_name(obj: &Value) -> String {
    if let Some(full) = obj
        .get("name")
        .and_then(|n| n.get("full"))
        .and_then(|v| v.as_str())
    {
        if !full.is_empty() {
            return full.to_string();
        }
    }
    if let Some(components) = obj
        .get("name")
        .and_then(|n| n.get("components"))
        .and_then(|v| v.as_array())
    {
        let joined: Vec<&str> = components
            .iter()
            .filter_map(|c| c.get("value").and_then(|v| v.as_str()))
            .collect();
        if !joined.is_empty() {
            return joined.join(" ");
        }
    }
    if let Some(address) = obj
        .get("emails")
        .and_then(|v| v.as_object())
        .and_then(|m| m.values().next())
        .and_then(|e| e.get("address"))
        .and_then(|v| v.as_str())
    {
        return address.to_string();
    }
    "Unnamed contact".to_string()
}

fn contact_matches(obj: &Value, filter: Option<&Value>) -> bool {
    let Some(filter) = filter else {
        return true;
    };
    let needle = match filter
        .get("text")
        .or_else(|| filter.get("name"))
        .or_else(|| filter.get("email"))
        .and_then(|v| v.as_str())
    {
        Some(t) if !t.is_empty() => t.to_lowercase(),
        _ => return true,
    };
    let mut hay = contact_display_name(obj).to_lowercase();
    if let Some(emails) = obj.get("emails").and_then(|v| v.as_object()) {
        for email in emails.values() {
            if let Some(address) = email.get("address").and_then(|v| v.as_str()) {
                hay.push(' ');
                hay.push_str(&address.to_lowercase());
            }
        }
    }
    if let Some(orgs) = obj.get("organizations") {
        let values: Vec<&Value> = match orgs {
            Value::Array(a) => a.iter().collect(),
            Value::Object(m) => m.values().collect(),
            _ => Vec::new(),
        };
        for org in values {
            if let Some(name) = org.get("name").and_then(|v| v.as_str()) {
                hay.push(' ');
                hay.push_str(&name.to_lowercase());
            }
        }
    }
    if let Some(notes) = obj.get("notes").and_then(|v| v.as_object()) {
        for note in notes.values() {
            if let Some(text) = note.get("note").and_then(|v| v.as_str()) {
                hay.push(' ');
                hay.push_str(&text.to_lowercase());
            }
        }
    }
    hay.contains(&needle)
}

pub async fn contact_card_query(client: &Client, account: &str, args: &Value) -> Value {
    ensure_default_objects(client, account).await;
    let filter = args.get("filter");
    let rows = client
        .query(
            "SELECT id, object FROM contacts WHERE account_email = $1",
            &[&account],
        )
        .await
        .unwrap_or_default();

    let mut matched: Vec<(String, Value)> = rows
        .iter()
        .filter_map(|row| {
            let id: String = row.get("id");
            let obj: Value = row.get("object");
            if contact_matches(&obj, filter) {
                Some((id, obj))
            } else {
                None
            }
        })
        .collect();
    matched.sort_by(|a, b| {
        contact_display_name(&a.1)
            .to_lowercase()
            .cmp(&contact_display_name(&b.1).to_lowercase())
    });

    let total = matched.len();
    let position = args.get("position").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
    let limit = args
        .get("limit")
        .and_then(|v| v.as_u64())
        .unwrap_or(u64::MAX) as usize;
    let ids: Vec<Value> = matched
        .into_iter()
        .skip(position)
        .take(limit)
        .map(|(id, _)| json!(id))
        .collect();

    json!({
        "accountId": account,
        "queryState": collab_state(client, account, "contacts").await,
        "canCalculateChanges": false,
        "position": position,
        "total": total,
        "ids": ids,
    })
}

pub async fn contact_card_get(client: &Client, account: &str, args: &Value) -> Value {
    let ids = extract_ids(args).unwrap_or_default();
    let mut list = Vec::new();
    let mut not_found = Vec::new();
    for id in ids {
        let row = client
            .query_opt(
                "SELECT object FROM contacts WHERE account_email = $1 AND id = $2",
                &[&account, &id],
            )
            .await
            .ok()
            .flatten();
        match row {
            Some(r) => {
                let mut obj = r
                    .get::<_, Value>("object")
                    .as_object()
                    .cloned()
                    .unwrap_or_default();
                obj.insert("id".to_string(), json!(id));
                obj.entry("@type".to_string()).or_insert(json!("Card"));
                list.push(Value::Object(obj));
            }
            None => not_found.push(json!(id)),
        }
    }
    json!({
        "accountId": account,
        "state": collab_state(client, account, "contacts").await,
        "list": list,
        "notFound": not_found,
    })
}

pub async fn contact_card_set(client: &Client, account: &str, args: &Value) -> Value {
    ensure_default_objects(client, account).await;
    let old_state = collab_state(client, account, "contacts").await;

    let mut created = Map::new();
    let mut not_created = Map::new();
    if let Some(Value::Object(create)) = args.get("create") {
        for (client_id, patch) in create {
            let id = Uuid::new_v4().to_string();
            let address_book_id = first_key(patch.get("addressBookIds"));
            match client
                .execute(
                    "INSERT INTO contacts (account_email, id, address_book_id, object, updated_at)
                     VALUES ($1, $2, $3, $4, clock_timestamp())",
                    &[&account, &id, &address_book_id, &patch],
                )
                .await
            {
                Ok(_) => created.insert(client_id.clone(), json!({ "id": id })),
                Err(e) => not_created.insert(
                    client_id.clone(),
                    json!({ "type": "serverFail", "description": e.to_string() }),
                ),
            };
        }
    }

    let mut updated = Map::new();
    let mut not_updated = Map::new();
    if let Some(Value::Object(update)) = args.get("update") {
        for (id, patch) in update {
            let row = client
                .query_opt(
                    "SELECT object FROM contacts WHERE account_email = $1 AND id = $2",
                    &[&account, &id],
                )
                .await
                .ok()
                .flatten();
            match row {
                Some(r) => {
                    let mut obj: Value = r.get("object");
                    apply_patch(&mut obj, patch);
                    let address_book_id = first_key(obj.get("addressBookIds"));
                    match client
                        .execute(
                            "UPDATE contacts SET object = $3, address_book_id = $4, updated_at = clock_timestamp()
                             WHERE account_email = $1 AND id = $2",
                            &[&account, &id, &obj, &address_book_id],
                        )
                        .await
                    {
                        Ok(_) => updated.insert(id.clone(), json!(null)),
                        Err(e) => not_updated.insert(
                            id.clone(),
                            json!({ "type": "serverFail", "description": e.to_string() }),
                        ),
                    };
                }
                None => {
                    not_updated.insert(id.clone(), json!({ "type": "notFound" }));
                }
            }
        }
    }

    let mut destroyed = Vec::new();
    let mut not_destroyed = Map::new();
    if let Some(Value::Array(ids)) = args.get("destroy") {
        for id_value in ids {
            if let Some(id) = id_value.as_str() {
                match client
                    .execute(
                        "DELETE FROM contacts WHERE account_email = $1 AND id = $2",
                        &[&account, &id],
                    )
                    .await
                {
                    Ok(0) => {
                        not_destroyed.insert(id.to_string(), json!({ "type": "notFound" }));
                    }
                    Ok(_) => destroyed.push(json!(id)),
                    Err(e) => {
                        not_destroyed.insert(
                            id.to_string(),
                            json!({ "type": "serverFail", "description": e.to_string() }),
                        );
                    }
                }
            }
        }
    }

    json!({
        "accountId": account,
        "oldState": old_state,
        "newState": collab_state(client, account, "contacts").await,
        "created": Value::Object(created),
        "notCreated": Value::Object(not_created),
        "updated": Value::Object(updated),
        "notUpdated": Value::Object(not_updated),
        "destroyed": destroyed,
        "notDestroyed": Value::Object(not_destroyed),
    })
}

/// VacationResponse/get: return the singleton vacation settings. An absent row
/// yields ONE default object (the webmail takes list[0] ?? {}).
pub async fn vacation_response_get(client: &Client, account: &str, _args: &Value) -> Value {
    let row = client
        .query_opt(
            "SELECT is_enabled, subject, text_body, html_body, from_date, to_date
             FROM vacation_responses WHERE account_email = $1",
            &[&account],
        )
        .await
        .ok()
        .flatten();
    let obj = match row {
        Some(r) => json!({
            "isEnabled": r.get::<_, bool>("is_enabled"),
            "subject": r.get::<_, String>("subject"),
            "textBody": r.get::<_, String>("text_body"),
            "htmlBody": r.get::<_, String>("html_body"),
            "fromDate": r.get::<_, Option<String>>("from_date"),
            "toDate": r.get::<_, Option<String>>("to_date"),
        }),
        None => json!({
            "isEnabled": false,
            "subject": "",
            "textBody": "",
            "htmlBody": "",
            "fromDate": Value::Null,
            "toDate": Value::Null,
        }),
    };
    json!({
        "accountId": account,
        "list": [obj],
        "notFound": [],
    })
}

/// A string field in a patch: absent => keep (None); null => clear; string => set.
fn patch_str(patch: &Map<String, Value>, key: &str) -> Option<Option<String>> {
    match patch.get(key) {
        None => None,
        Some(Value::Null) => Some(None),
        Some(Value::String(s)) => Some(Some(s.clone())),
        Some(_) => Some(None),
    }
}

/// VacationResponse/set: update the singleton vacation settings row.
pub async fn vacation_response_set(client: &Client, account: &str, args: &Value) -> Value {
    let mut updated = Map::new();
    let mut not_updated = Map::new();

    if let Some(Value::Object(update)) = args.get("update") {
        let Some(patch) = update.get("singleton") else {
            not_updated.insert(
                "singleton".to_string(),
                json!({ "type": "invalidArguments", "description": "singleton patch required" }),
            );
            return json!({
                "accountId": account,
                "updated": Value::Object(updated),
                "notUpdated": Value::Object(not_updated),
            });
        };
        let patch = patch.as_object().unwrap_or(&Map::new()).clone();

        let is_enabled = match patch.get("isEnabled") {
            Some(v) => Some(v.as_bool().unwrap_or(false)),
            None => None,
        };

        let subject = patch_str(&patch, "subject");
        let text_body = patch_str(&patch, "textBody");
        let html_body = patch_str(&patch, "htmlBody");
        let from_date = patch_str(&patch, "fromDate");
        let to_date = patch_str(&patch, "toDate");

        // Read existing row (if any) to preserve fields not in the patch.
        let existing = client
            .query_opt(
                "SELECT is_enabled, subject, text_body, html_body, from_date, to_date
                 FROM vacation_responses WHERE account_email = $1",
                &[&account],
            )
            .await
            .ok()
            .flatten();
        let (e_enabled, e_subject, e_text, e_html, e_from, e_to) = match existing {
            Some(r) => (
                r.get::<_, bool>("is_enabled"),
                r.get::<_, String>("subject"),
                r.get::<_, String>("text_body"),
                r.get::<_, String>("html_body"),
                r.get::<_, Option<String>>("from_date"),
                r.get::<_, Option<String>>("to_date"),
            ),
            None => (false, String::new(), String::new(), String::new(), None, None),
        };
        let v_enabled = is_enabled.unwrap_or(e_enabled);
        let v_subject = match subject { Some(s) => s.unwrap_or_default(), None => e_subject };
        let v_text = match text_body { Some(s) => s.unwrap_or_default(), None => e_text };
        let v_html = match html_body { Some(s) => s.unwrap_or_default(), None => e_html };
        let v_from = match from_date { Some(s) => s, None => e_from };
        let v_to = match to_date { Some(s) => s, None => e_to };

        // Upsert
        let _ = client
            .execute(
                "INSERT INTO vacation_responses
                    (account_email, is_enabled, subject, text_body, html_body, from_date, to_date, updated_at)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, clock_timestamp())
                 ON CONFLICT (account_email) DO UPDATE SET
                    is_enabled = EXCLUDED.is_enabled,
                    subject = EXCLUDED.subject,
                    text_body = EXCLUDED.text_body,
                    html_body = EXCLUDED.html_body,
                    from_date = EXCLUDED.from_date,
                    to_date = EXCLUDED.to_date,
                    updated_at = clock_timestamp()",
                &[&account, &v_enabled, &v_subject, &v_text, &v_html, &v_from, &v_to],
            )
            .await;
        updated.insert("singleton".to_string(), json!(null));
    } else {
        not_updated.insert(
            "singleton".to_string(),
            json!({ "type": "invalidArguments", "description": "update block required" }),
        );
    }

    json!({
        "accountId": account,
        "updated": Value::Object(updated),
        "notUpdated": Value::Object(not_updated),
    })
}

/// SieveScript/get: list all scripts for the account (no ids -> all).
pub async fn sieve_script_get(client: &Client, account: &str, _args: &Value) -> Value {
    let rows = client
        .query(
            "SELECT id, name, is_active, blob_id FROM sieve_scripts WHERE account_email = $1 ORDER BY created_at",
            &[&account],
        )
        .await
        .unwrap_or_default();
    let list: Vec<Value> = rows
        .iter()
        .map(|r| {
            json!({
                "id": r.get::<_, uuid::Uuid>("id").to_string(),
                "name": r.get::<_, String>("name"),
                "isActive": r.get::<_, bool>("is_active"),
                "blobId": r.get::<_, String>("blob_id"),
            })
        })
        .collect();
    json!({
        "accountId": account,
        "list": list,
    })
}

/// SieveScript/set: create / update / destroy scripts. One active script per account.
pub async fn sieve_script_set(client: &Client, account: &str, args: &Value) -> Value {
    let mut created = Map::new();
    let mut not_created = Map::new();
    let mut updated = Map::new();
    let mut not_updated = Map::new();
    let mut destroyed = Vec::new();
    let mut not_destroyed = Map::new();

    // create: {client_id: {name?, blobId}}
    if let Some(Value::Object(create)) = args.get("create") {
        for (client_id, script) in create {
            let blob_id = script.get("blobId").and_then(|v| v.as_str()).unwrap_or("");
            if blob_id.is_empty() {
                not_created.insert(
                    client_id.clone(),
                    json!({ "type": "invalidArguments", "description": "blobId required" }),
                );
                continue;
            }
            // Only one active script per account: deactivate any existing active script.
            let _ = client
                .execute(
                    "UPDATE sieve_scripts SET is_active = FALSE WHERE account_email = $1 AND is_active = TRUE",
                    &[&account],
                )
                .await;
            let new_uuid = Uuid::new_v4();
            let name = script.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
            match client
                .execute(
                    "INSERT INTO sieve_scripts (id, account_email, name, blob_id, is_active)
                     VALUES ($1, $2, $3, $4, TRUE)",
                    &[&new_uuid, &account, &name, &blob_id],
                )
                .await
            {
                Ok(_) => created.insert(client_id.clone(), json!({ "id": new_uuid.to_string() })),
                Err(e) => not_created.insert(
                    client_id.clone(),
                    json!({ "type": "serverFail", "description": e.to_string() }),
                ),
            };
        }
    }

    // update: {id: {name?, blobId?, isActive?}}
    if let Some(Value::Object(update)) = args.get("update") {
        for (id, patch) in update {
            let Ok(uuid) = Uuid::parse_str(id) else {
                not_updated.insert(id.clone(), json!({ "type": "notFound" }));
                continue;
            };
            // Check existence
            let row = client
                .query_opt(
                    "SELECT id FROM sieve_scripts WHERE account_email = $1 AND id = $2",
                    &[&account, &uuid],
                )
                .await
                .ok()
                .flatten();
            if row.is_none() {
                not_updated.insert(id.clone(), json!({ "type": "notFound" }));
                continue;
            }
            // isActive: if true, deactivate all other active scripts for the account.
            if let Some(v) = patch.get("isActive") {
                if let Some(b) = v.as_bool() {
                    if b {
                        let _ = client
                            .execute(
                                "UPDATE sieve_scripts SET is_active = FALSE WHERE account_email = $1 AND is_active = TRUE AND id <> $2",
                                &[&account, &uuid],
                            )
                            .await;
                    }
                    let _ = client
                        .execute(
                            "UPDATE sieve_scripts SET is_active = $1 WHERE account_email = $2 AND id = $3",
                            &[&b, &account, &uuid],
                        )
                        .await;
                }
            }
            // name
            if let Some(name) = patch.get("name").and_then(|v| v.as_str()) {
                let _ = client
                    .execute(
                        "UPDATE sieve_scripts SET name = $1 WHERE account_email = $2 AND id = $3",
                        &[&name, &account, &uuid],
                    )
                    .await;
            }
            // blobId
            if let Some(blob_id) = patch.get("blobId").and_then(|v| v.as_str()) {
                let _ = client
                    .execute(
                        "UPDATE sieve_scripts SET blob_id = $1 WHERE account_email = $2 AND id = $3",
                        &[&blob_id, &account, &uuid],
                    )
                    .await;
            }
            updated.insert(id.clone(), json!(null));
        }
    }

    // destroy: [id]
    if let Some(Value::Array(ids)) = args.get("destroy") {
        for id in ids {
            if let Some(id) = id.as_str() {
                let Ok(uuid) = Uuid::parse_str(id) else {
                    not_destroyed.insert(id.to_string(), json!({ "type": "notFound" }));
                    continue;
                };
                let n = client
                    .execute(
                        "DELETE FROM sieve_scripts WHERE account_email = $1 AND id = $2",
                        &[&account, &uuid],
                    )
                    .await;
                match n {
                    Ok(n) if n > 0 => { destroyed.push(json!(id)); }
                    _ => { not_destroyed.insert(id.to_string(), json!({ "type": "notFound" })); }
                }
            }
        }
    }

    json!({
        "accountId": account,
        "created": Value::Object(created),
        "notCreated": Value::Object(not_created),
        "updated": Value::Object(updated),
        "notUpdated": Value::Object(not_updated),
        "destroyed": destroyed,
        "notDestroyed": Value::Object(not_destroyed),
    })
}

// ------------------- RFC 8620 §5.3 result references -----------------------

/// Replace `#arg` back-references with values evaluated from prior responses.
fn resolve_result_refs(args: &Value, prior: &HashMap<String, Value>) -> Value {
    let Some(map) = args.as_object() else {
        return args.clone();
    };
    let mut out = map.clone();
    let mut resolved: Vec<(String, Value, String)> = Vec::new();
    for (key, value) in map {
        if let Some(stripped) = key.strip_prefix('#') {
            if let Some(evaluated) = eval_result_ref(value, prior) {
                resolved.push((stripped.to_string(), evaluated, key.clone()));
            }
        }
    }
    for (stripped, value, original) in resolved {
        out.remove(&original);
        out.insert(stripped, value);
    }
    Value::Object(out)
}

fn eval_result_ref(reference: &Value, prior: &HashMap<String, Value>) -> Option<Value> {
    let result_of = reference.get("resultOf")?.as_str()?;
    let path = reference.get("path")?.as_str()?;
    eval_path(prior.get(result_of)?, path)
}

/// Minimal JSON pointer walk supporting object keys, array indices and `*`.
fn eval_path(base: &Value, path: &str) -> Option<Value> {
    let mut current = vec![base.clone()];
    for segment in path.split('/').filter(|s| !s.is_empty()) {
        let mut next = Vec::new();
        for value in current {
            match segment {
                "*" => {
                    if let Value::Array(items) = value {
                        next.extend(items);
                    }
                }
                _ => {
                    if let Value::Object(map) = &value {
                        if let Some(found) = map.get(segment) {
                            next.push(found.clone());
                        }
                    }
                }
            }
        }
        current = next;
    }
    Some(match current.len() {
        0 => Value::Array(Vec::new()),
        1 => current.pop().unwrap(),
        _ => {
            let mut flat = Vec::new();
            for value in current {
                match value {
                    Value::Array(items) => flat.extend(items),
                    other => flat.push(other),
                }
            }
            Value::Array(flat)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jmap_throttle_key_is_ip_and_lowercased_email() {
        assert_eq!(
            jmap_throttle_key("203.0.113.9", "  Bob@Example.COM "),
            "jmap|203.0.113.9|bob@example.com"
        );
    }

    #[test]
    fn client_ip_prefers_first_x_forwarded_for_hop() {
        let mut headers = HeaderMap::new();
        headers.insert(
            "x-forwarded-for",
            HeaderValue::from_static("203.0.113.9, 10.0.0.1"),
        );
        assert_eq!(client_ip(&headers), "203.0.113.9");
    }

    #[test]
    fn client_ip_falls_back_to_x_real_ip_then_unknown() {
        let mut headers = HeaderMap::new();
        headers.insert("x-real-ip", HeaderValue::from_static("198.51.100.7"));
        assert_eq!(client_ip(&headers), "198.51.100.7");
        assert_eq!(client_ip(&HeaderMap::new()), "unknown");
    }

    #[test]
    fn jmap_locks_the_throttle_key_like_other_logins() {
        use crate::login_guard::{Gate, LoginThrottle};
        let t = LoginThrottle::new();
        let key = jmap_throttle_key("203.0.113.9", "bob@example.com");
        for _ in 0..crate::login_guard::MAX_FAILURES {
            assert!(matches!(t.check(&key), Gate::Allow { .. }));
            t.record_failure(&key);
        }
        assert!(matches!(t.check(&key), Gate::Locked { .. }));
    }

    #[test]
    fn submission_target_reads_the_true_mailbox() {
        let args = json!({
            "onSuccessUpdateEmail": {
                "#submit": {
                    "mailboxIds/Sent": true,
                    "mailboxIds/Drafts": null,
                    "keywords/$draft": null
                }
            }
        });
        assert_eq!(submission_target(&args).as_deref(), Some("Sent"));
        assert_eq!(submission_target(&json!({})), None);
    }

    #[test]
    fn builds_alternative_and_attachment_parts() {
        let obj = json!({
            "from": [{ "email": "me@x.local" }],
            "to": [{ "email": "you@x.local" }],
            "subject": "Hi",
            "bodyValues": {
                "text": { "value": "plain" },
                "html": { "value": "<p>rich</p>" }
            },
            "textBody": [{ "partId": "text", "type": "text/plain" }],
            "htmlBody": [{ "partId": "html", "type": "text/html" }],
        });

        let text = String::from_utf8(build_rfc822_from_jmap(&obj, "me@x.local")).unwrap();
        assert!(text.contains("Content-Type: multipart/alternative"));
        assert!(text.contains("plain") && text.contains("<p>rich</p>"));

        let mut obj = obj.clone();
        obj["attachments"] = json!([{
            "blobId": upload_blob_id(b"data"),
            "name": "a.txt",
            "type": "text/plain",
        }]);
        let text = String::from_utf8(build_rfc822_from_jmap(&obj, "me@x.local")).unwrap();
        assert!(text.contains("multipart/mixed"));
        assert!(text.contains("filename=\"a.txt\""));
        // Text attachments are 7bit, not base64 (spam-filter friendly), and
        // the Message-ID carries the sender domain.
        assert!(text.contains("Content-Transfer-Encoding: 7bit"));
        assert!(text.contains("data"));
        assert!(text.contains("@x.local>"));
    }


    #[test]
    fn attachment_encoding_text_vs_binary() {
        assert_eq!(attachment_encoding("text/plain", b"hello\nworld\n").0, "7bit");
        let (enc, body) = attachment_encoding("text/plain; charset=utf-8", "caf\u{e9} notes\n".as_bytes());
        assert_eq!(enc, "quoted-printable");
        assert!(body.contains("caf=C3=A9"), "{body}");
        assert_eq!(attachment_encoding("application/pdf", b"%PDF\x00\x01").0, "base64");
        assert_eq!(attachment_encoding("text/plain", b"a\x00b").0, "base64");
        // Long line forces QP soft breaks, never a >76 column line.
        let (enc, body) = attachment_encoding("text/plain", &vec![b'x'; 500]);
        assert_eq!(enc, "quoted-printable");
        assert!(body.lines().all(|l| l.len() <= 76));
    }

    #[test]
    fn message_id_domain_from_sender() {
        assert_eq!(message_id_domain("user@demo.local"), "demo.local");
        assert_eq!(message_id_domain("User@Example.COM"), "example.com");
        assert_eq!(message_id_domain("broken"), "affinmail.local");
        assert_eq!(message_id_domain("a@nodot"), "affinmail.local");
    }

    #[test]
    fn parses_basic_header() {
        let mut h = HeaderMap::new();
        h.insert(
            header::AUTHORIZATION,
            "Basic dXNlckB4LmxvY2FsOnB3".parse().unwrap(),
        );
        let (email, pass) = parse_basic(&h).unwrap();
        assert_eq!(email, "user@x.local");
        assert_eq!(pass, "pw");
    }

    #[test]
    fn resolves_result_reference_ids() {
        let mut prior = HashMap::new();
        prior.insert("0".to_string(), json!({ "ids": ["a", "b"], "total": 2 }));
        let args = json!({
            "accountId": "u@x",
            "#ids": { "resultOf": "0", "name": "CalendarEvent/query", "path": "/ids" }
        });
        let resolved = resolve_result_refs(&args, &prior);
        assert_eq!(resolved["ids"], json!(["a", "b"]));
        assert!(resolved.get("#ids").is_none());
    }

    #[test]
    fn resolves_wildcard_result_reference() {
        let mut prior = HashMap::new();
        prior.insert(
            "0".to_string(),
            json!({ "list": [{ "id": "t1", "emailIds": ["e1", "e2"] }] }),
        );
        let args = json!({
            "#ids": { "resultOf": "0", "name": "Thread/get", "path": "/list/*/emailIds" }
        });
        let resolved = resolve_result_refs(&args, &prior);
        assert_eq!(resolved["ids"], json!(["e1", "e2"]));
    }

    #[test]
    fn flattens_and_filter_into_search_fields() {
        let filter = json!({
            "operator": "AND",
            "conditions": [
                { "inMailbox": "INBOX" },
                { "from": "alice" },
                { "subject": "invoice" },
                { "hasKeyword": "$flagged" }
            ]
        });
        let (mailbox, fields, keyword) = flatten_filter(Some(&filter));
        assert_eq!(mailbox.as_deref(), Some("INBOX"));
        assert_eq!(keyword.as_deref(), Some("$flagged"));
        assert_eq!(fields.len(), 2);
        assert!(fields.iter().any(|f| f.key == "FROM" && f.value == "alice"));
        assert!(fields.iter().any(|f| f.key == "SUBJECT" && f.value == "invoice"));
    }

    #[test]
    fn query_without_mailbox_searches_all_folders() {
        // Starred/Snoozed and text search send no inMailbox: every folder.
        assert_eq!(
            query_folders(None, vec!["INBOX".into(), "Drafts".into(), "Sent".into()]),
            vec!["INBOX", "Drafts", "Sent"]
        );
        // A named mailbox stays scoped to that mailbox.
        assert_eq!(
            query_folders(Some("Junk".into()), vec!["INBOX".into()]),
            vec!["Junk"]
        );
    }

    #[test]
    fn flatten_handles_single_condition_and_empty() {
        let single = json!({ "text": "hello" });
        let (mailbox, fields, keyword) = flatten_filter(Some(&single));
        assert!(mailbox.is_none());
        assert!(keyword.is_none());
        assert_eq!(fields.len(), 1);
        assert_eq!(fields[0].key, "TEXT");

        let (m, f, k) = flatten_filter(None);
        assert!(m.is_none() && f.is_empty() && k.is_none());
    }

    #[test]
    fn flattens_date_filters_to_imap_since_before() {
        let filter = json!({ "operator": "AND", "conditions": [
            { "after": "2026-12-01" },
            { "before": "2026-12-31T23:59:59Z" },
            { "after": "not-a-date" }
        ]});
        let (_, fields, _) = flatten_filter(Some(&filter));
        assert!(fields.iter().any(|f| f.key == "SINCE" && f.value == "01-Dec-2026"));
        assert!(fields.iter().any(|f| f.key == "BEFORE" && f.value == "31-Dec-2026"));
        // The bogus date is dropped, not passed through.
        assert!(!fields.iter().any(|f| f.value == "not-a-date"));
    }

    #[test]
    fn message_blob_id_roundtrips() {
        let blob = message_blob_id("INBOX", 42, 7);
        assert!(blob.starts_with("m~"));
        let (folder, uid, part) = decode_message_blob(&blob).unwrap();
        assert_eq!(folder, "INBOX");
        assert_eq!(uid, 42);
        assert_eq!(part, 7);
    }

    #[test]
    fn upload_blob_id_embeds_and_decodes_bytes() {
        let data = b"hello attachment bytes";
        let blob = upload_blob_id(data);
        assert!(blob.starts_with("u~"));
        assert_eq!(decode_upload_blob(&blob).unwrap(), data);
    }

    #[test]
    fn unknown_blob_is_rejected() {
        assert!(decode_message_blob("x~nope").is_none());
        assert!(decode_upload_blob("m~abc").is_none());
    }

    #[test]
    fn builds_plain_text_message() {
        let obj = json!({
            "from": [{ "email": "me@x.local", "name": "Me" }],
            "to": [{ "email": "you@y.local" }],
            "subject": "Hi",
            "bodyValues": { "body": { "value": "hello world" } },
            "textBody": [{ "partId": "body", "type": "text/plain" }],
        });
        let raw = build_rfc822_from_jmap(&obj, "me@x.local");
        let text = String::from_utf8(raw).unwrap();
        assert!(text.contains("Subject: Hi"));
        assert!(text.contains("Content-Type: text/plain; charset=utf-8"));
        assert!(text.trim_end().ends_with("hello world"));
    }

    #[test]
    fn builds_multipart_with_attachment() {
        let blob = upload_blob_id(b"ATTACH-DATA");
        let obj = json!({
            "from": [{ "email": "me@x.local" }],
            "to": [{ "email": "you@y.local" }],
            "subject": "With file",
            "bodyValues": { "body": { "value": "see attached" } },
            "textBody": [{ "partId": "body", "type": "text/plain" }],
            "attachments": [{ "blobId": blob, "name": "note.txt", "type": "text/plain" }],
        });
        let raw = build_rfc822_from_jmap(&obj, "me@x.local");
        let text = String::from_utf8(raw).unwrap();
        assert!(text.contains("multipart/mixed"));
        assert!(text.contains("Content-Disposition: attachment; filename=\"note.txt\""));
        // Text attachment: 7bit, not base64.
        assert!(text.contains("Content-Transfer-Encoding: 7bit"));
        // Round-trip through the parser: the attachment must be listed.
        let parsed = MessageParser::default().parse(text.as_bytes()).unwrap();
        assert_eq!(parsed.attachment_count(), 1);
        let att = parsed.attachments().next().unwrap();
        assert_eq!(att.attachment_name(), Some("note.txt"));
        assert_eq!(part_body_bytes(att).unwrap(), b"ATTACH-DATA");
    }

    #[test]
    fn parses_full_rspamd_authentication_results() {
        // Shape Rspamd stamps: three methods, domains, and a key-size comment.
        let raw = "mx.affinmail.com; \
            spf=pass (mailfrom) smtp.mailfrom=example.com; \
            dkim=pass (2048-bit key; secure) header.d=example.com header.i=@example.com header.b=abc; \
            dmarc=pass (p=reject sp=reject dis=none) header.from=example.com";
        let out = parse_authentication_results(&[raw.to_string()]);
        assert_eq!(out["spf"]["result"], "pass");
        assert_eq!(out["spf"]["domain"], "example.com");
        assert_eq!(out["dkim"]["result"], "pass");
        assert_eq!(out["dkim"]["domain"], "example.com");
        assert_eq!(out["dkim"]["keyBits"], 2048);
        assert_eq!(out["dmarc"]["result"], "pass");
        assert_eq!(out["dmarc"]["domain"], "example.com");
    }

    #[test]
    fn parses_failures_without_inventing_dkim_key_size() {
        let raw = "mx.example.net; spf=fail smtp.mailfrom=bad.example; \
            dkim=fail header.d=bad.example; dmarc=fail header.from=bad.example";
        let out = parse_authentication_results(&[raw.to_string()]);
        assert_eq!(out["spf"]["result"], "fail");
        assert_eq!(out["dkim"]["result"], "fail");
        assert_eq!(out["dkim"]["domain"], "bad.example");
        assert!(out["dkim"].get("keyBits").is_none());
        assert_eq!(out["dmarc"]["result"], "fail");
    }

    #[test]
    fn absent_or_malformed_results_stay_null_never_pass() {
        assert_eq!(parse_authentication_results(&[]), Value::Null);
        assert_eq!(
            parse_authentication_results(&["this is not an auth header".to_string()]),
            Value::Null
        );
        // A method with no result token is not a pass.
        let out = parse_authentication_results(&["mx; spf=".to_string()]);
        assert_eq!(out, Value::Null);
    }

    #[test]
    fn pass_wins_over_fail_across_hops() {
        let raw = "hop1; dkim=fail header.d=a.example; hop2; dkim=pass header.d=a.example";
        let out = parse_authentication_results(&[raw.to_string()]);
        assert_eq!(out["dkim"]["result"], "pass");
    }

    #[test]
    fn unrelated_methods_are_ignored() {
        let raw = "mx; arc=pass; spf=pass smtp.mailfrom=a.example";
        let out = parse_authentication_results(&[raw.to_string()]);
        assert_eq!(out["spf"]["result"], "pass");
        assert!(out.get("arc").is_none());
    }

    // A crafted message with a real Authentication-Results header and one
    // attachment must expose both through the JMAP mapping (server-side
    // exposure), without needing a live mail server.
    #[test]
    fn rfc822_exposes_auth_results_and_real_attachments() {
        let raw = b"From: Alice <alice@example.com>\r\n\
To: bob@affinmail.local\r\n\
Subject: Hi\r\n\
Date: Fri, 1 Dec 2026 10:00:00 +0000\r\n\
Authentication-Results: mx.affinmail.local; spf=pass smtp.mailfrom=example.com; dkim=pass (2048-bit key) header.d=example.com; dmarc=pass header.from=example.com\r\n\
MIME-Version: 1.0\r\n\
Content-Type: multipart/mixed; boundary=\"b\"\r\n\
\r\n\
--b\r\n\
Content-Type: text/plain; charset=utf-8\r\n\
\r\n\
Hello world\r\n\
--b\r\n\
Content-Type: application/pdf; name=\"doc.pdf\"\r\n\
Content-Transfer-Encoding: base64\r\n\
Content-Disposition: attachment; filename=\"doc.pdf\"\r\n\
\r\n\
JVBERi0xLjQK\r\n\
--b--\r\n";
        let out = parse_rfc822_to_jmap(raw, "INBOX", 7, &[], true).unwrap();
        assert_eq!(out["authResults"]["spf"]["result"], "pass");
        assert_eq!(out["authResults"]["spf"]["domain"], "example.com");
        assert_eq!(out["authResults"]["dkim"]["keyBits"], 2048);
        assert_eq!(out["authResults"]["dmarc"]["result"], "pass");
        assert_eq!(out["attachments"][0]["name"], "doc.pdf");
        assert_eq!(out["attachments"][0]["type"], "application/pdf");
        let blob = out["attachments"][0]["blobId"].as_str().unwrap();
        let (folder, uid, _part) = decode_message_blob(blob).unwrap();
        assert_eq!(folder, "INBOX");
        assert_eq!(uid, 7);
        assert!(out["attachments"][0]["size"].as_u64().unwrap() > 0);
    }

    #[test]
    fn rfc822_without_auth_results_is_null_never_pass() {
        let raw = b"From: a@b.com\r\n\
To: c@d.com\r\n\
Subject: x\r\n\
Date: Fri, 1 Dec 2026 10:00:00 +0000\r\n\
\r\n\
body\r\n";
        let out = parse_rfc822_to_jmap(raw, "INBOX", 1, &[], true).unwrap();
        assert_eq!(out["authResults"], Value::Null);
        assert_eq!(out["attachments"].as_array().unwrap().len(), 0);
    }

    #[test]
    fn sso_session_authorizes_live_scoped_token_only() {
        let mut sessions = HashMap::new();
        sessions.insert(
            "aff_cli_live".to_string(),
            ("alex@example.com".to_string(), 1000),
        );
        sessions.insert(
            "aff_cli_dead".to_string(),
            ("alex@example.com".to_string(), 500),
        );
        // Live and scoped to the mailbox.
        assert!(sso_session_authorizes(&sessions, "alex@example.com", "aff_cli_live", 999));
        // Expired.
        assert!(!sso_session_authorizes(&sessions, "alex@example.com", "aff_cli_dead", 999));
        // Wrong mailbox (no privilege climb to another mailbox).
        assert!(!sso_session_authorizes(&sessions, "other@example.com", "aff_cli_live", 999));
        // Unknown token.
        assert!(!sso_session_authorizes(&sessions, "alex@example.com", "aff_cli_nope", 999));
    }
}