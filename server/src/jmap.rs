// jmap.rs — Batch 3 JMAP layer (RFC 8620/8621 subset) backed by mail_imap.
// The webmail (webmail/src/lib/jmap.ts) talks JMAP to /jmap/session and /jmap/;
// this module answers those two endpoints for accounts present in mail_users.
// Credentials arrive as HTTP Basic (email:password) — the same creds the browser
// already holds in sessionStorage — and are reused for Dovecot IMAP.

use axum::{
    body::Bytes,
    extract::Path,
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use base64::Engine;
use chrono::{TimeZone, Utc};
use mail_parser::{Addr, Address, MessageParser, MimeHeaders};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use tokio_postgres::Client;
use uuid::Uuid;

use crate::{mail_imap, provision_db};

/// An uploaded attachment held in memory between `POST /jmap/upload` and the
/// `Email/set` that references it. ponytail: process-local, lost on restart;
/// move to disk/S3 (STORAGE_LOCAL_PATH) if attachments must survive a restart.
struct StoredBlob {
    name: String,
    ctype: String,
    data: Vec<u8>,
}

fn blob_store() -> &'static Mutex<HashMap<String, StoredBlob>> {
    static STORE: OnceLock<Mutex<HashMap<String, StoredBlob>>> = OnceLock::new();
    STORE.get_or_init(|| Mutex::new(HashMap::new()))
}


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

/// Verify HTTP Basic mailbox credentials (mailbox must exist and Dovecot must
/// accept the password). Returns the account email on success. Shared by the
/// scheduled-send API so it uses the same auth model as /jmap.
pub async fn authenticate(headers: &HeaderMap) -> Option<String> {
    let (email, password) = parse_basic(headers)?;
    if !mailbox_exists(&email).await {
        return None;
    }
    if !verify_credentials(&email, &password).await {
        return None;
    }
    Some(email)
}

/// GET /jmap/session
pub async fn session(headers: HeaderMap) -> Response {
    let (email, password) = match parse_basic(&headers) {
        Some(c) => c,
        None => return unauthorized(),
    };
    if !mailbox_exists(&email).await {
        return unauthorized();
    }
    if !verify_credentials(&email, &password).await {
        return unauthorized();
    }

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
            "urn:ietf:params:jmap:contacts": {}
        }
    });
    Json(body).into_response()
}

/// POST /jmap/upload/{accountId}/{name} — store an attachment blob and return
/// its id so a later Email/set can reference it.
pub async fn upload(
    headers: HeaderMap,
    Path((account, name)): Path<(String, String)>,
    body: Bytes,
) -> Response {
    let (email, password) = match parse_basic(&headers) {
        Some(c) => c,
        None => return unauthorized(),
    };
    if !mailbox_exists(&email).await || !verify_credentials(&email, &password).await {
        return unauthorized();
    }
    if account != email {
        return (StatusCode::FORBIDDEN, "account mismatch").into_response();
    }
    let ctype = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("application/octet-stream")
        .to_string();
    let blob_id = Uuid::new_v4().to_string();
    let size = body.len();
    blob_store().lock().unwrap().insert(
        blob_id.clone(),
        StoredBlob {
            name,
            ctype: ctype.clone(),
            data: body.to_vec(),
        },
    );
    Json(json!({ "blobId": blob_id, "type": ctype, "size": size })).into_response()
}

/// GET /jmap/download/{accountId}/{blobId}/{name} — return an uploaded blob.
/// ponytail: only serves blobs uploaded this process; received-message
/// attachment extraction belongs with the message view, not draft/sent.
pub async fn download(
    headers: HeaderMap,
    Path((_account, blob_id, _name)): Path<(String, String, String)>,
) -> Response {
    let (email, _password) = match parse_basic(&headers) {
        Some(c) => c,
        None => return unauthorized(),
    };
    if !mailbox_exists(&email).await {
        return unauthorized();
    }
    let blob = blob_store()
        .lock()
        .unwrap()
        .get(&blob_id)
        .map(|b| (b.ctype.clone(), b.data.clone()));
    match blob {
        Some((ctype, data)) => ([(header::CONTENT_TYPE, ctype)], data).into_response(),
        None => (StatusCode::NOT_FOUND, "blob not found").into_response(),
    }
}

/// Dispatch one mail method. Public so integration tests exercise the real
/// JMAP⇄IMAP path without an HTTP auth round trip.
pub async fn dispatch_mail(email: &str, password: &str, name: &str, args: &Value) -> Value {
    match name {
        "Mailbox/get" => mailbox_get(email, password, args).await,
        "Identity/get" => identity_get(email),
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
pub async fn jmap(headers: HeaderMap, body: Bytes) -> Response {
    let (email, password) = match parse_basic(&headers) {
        Some(c) => c,
        None => return unauthorized(),
    };
    if !mailbox_exists(&email).await {
        return unauthorized();
    }
    if !verify_credentials(&email, &password).await {
        return unauthorized();
    }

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
            "Calendar/get" | "CalendarEvent/query" | "CalendarEvent/get"
            | "CalendarEvent/set" | "AddressBook/get" | "ContactCard/query"
            | "ContactCard/get" | "ContactCard/set" => {
                let result = collab_method(&email, name, &args).await;
                json!([name, result, cid])
            }
            "Mailbox/get" | "Identity/get" | "Email/query" | "Email/get" | "Thread/get"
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
    // Ensure the standard role folders exist so the webmail can resolve the
    // Drafts/Sent mailbox ids on a fresh account (and the counts are truthful).
    // Fall back to a plain list if the account cannot create folders.
    let folders = match mail_imap::ensure_standard_folders(email.to_string(), password.to_string())
        .await
    {
        Ok(f) => f,
        Err(_) => mail_imap::list_folders(email.to_string(), password.to_string())
            .await
            .unwrap_or_default(),
    };

    let mut list = Vec::with_capacity(folders.len());
    for f in folders {
        let (total, unseen) =
            mail_imap::folder_counts(email.to_string(), password.to_string(), f.name.clone())
                .await
                .unwrap_or((0, 0));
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

fn identity_get(email: &str) -> Value {
    json!({
        "list": [{
            "id": "1",
            "email": email,
            "name": email,
            "replyTo": Value::Null,
        }],
        "notFound": []
    })
}

async fn email_query(email: &str, password: &str, args: &Value) -> Value {
    let folder = args
        .get("filter")
        .and_then(|f| f.get("inMailbox"))
        .and_then(|v| v.as_str())
        .unwrap_or("INBOX");
    let text = args
        .get("filter")
        .and_then(|f| f.get("text"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(100) as usize;
    let position = args.get("position").and_then(|v| v.as_u64()).unwrap_or(0) as usize;

    let uids = if text.is_empty() {
        mail_imap::search_basic(
            email.to_string(),
            password.to_string(),
            folder.to_string(),
            "".to_string(),
        )
        .await
        .unwrap_or_default()
    } else {
        mail_imap::search_basic(
            email.to_string(),
            password.to_string(),
            folder.to_string(),
            text.to_string(),
        )
        .await
        .unwrap_or_default()
    };

    let total = uids.len();
    let paged: Vec<u32> = uids.into_iter().skip(position).take(limit).collect();
    let ids: Vec<String> = paged.iter().map(|uid| format!("{}:{}", folder, uid)).collect();

    json!({
        "accountId": email,
        "queryState": "0",
        "canCalculateChanges": false,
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

    let mut list = Vec::new();
    let mut not_found = Vec::new();

    for id in ids {
        let (folder, uid_str) = match id.split_once(':') {
            Some(p) => p,
            None => {
                not_found.push(id);
                continue;
            }
        };
        let uid: u32 = match uid_str.parse() {
            Ok(u) => u,
            Err(_) => {
                not_found.push(id);
                continue;
            }
        };

        let rfc822 = match mail_imap::fetch_message(
            email.to_string(),
            password.to_string(),
            folder.to_string(),
            uid,
        )
        .await
        {
            Ok(b) => b,
            Err(_) => {
                not_found.push(id);
                continue;
            }
        };

        let flags = match mail_imap::fetch_flags(
            email.to_string(),
            password.to_string(),
            folder.to_string(),
            uid,
        )
        .await
        {
            Ok(f) => f,
            Err(_) => Vec::new(),
        };

        let parsed = match parse_rfc822_to_jmap(&rfc822, folder, uid, &flags) {
            Some(e) => e,
            None => {
                not_found.push(id);
                continue;
            }
        };
        list.push(parsed);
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
    headers: HeaderMap,
    Path((account_id, blob_id, name)): Path<(String, String, String)>,
) -> Response {
    let (email, password) = match parse_basic(&headers) {
        Some(c) => c,
        None => return unauthorized(),
    };
    if account_id != email {
        return unauthorized();
    }

    let mut parts = blob_id.rsplitn(3, ':');
    let index: usize = match parts.next().and_then(|s| s.parse().ok()) {
        Some(i) => i,
        None => return (StatusCode::BAD_REQUEST, "bad blobId").into_response(),
    };
    let uid: u32 = match parts.next().and_then(|s| s.parse().ok()) {
        Some(u) => u,
        None => return (StatusCode::BAD_REQUEST, "bad blobId").into_response(),
    };
    let folder = match parts.next() {
        Some(f) if !f.is_empty() => f.to_string(),
        _ => return (StatusCode::BAD_REQUEST, "bad blobId").into_response(),
    };

    let raw = match mail_imap::fetch_message(email.clone(), password, folder, uid).await {
        Ok(b) => b,
        Err(_) => return (StatusCode::NOT_FOUND, "message not found").into_response(),
    };
    let parsed = match MessageParser::default().parse(&raw) {
        Some(m) => m,
        None => return (StatusCode::UNPROCESSABLE_ENTITY, "unparseable message").into_response(),
    };
    let part = match parsed.attachment(index) {
        Some(p) => p,
        None => return (StatusCode::NOT_FOUND, "attachment not found").into_response(),
    };
    let bytes = part.contents().to_vec();
    let ctype = part
        .content_type()
        .map(|ct| {
            let sub = ct.c_subtype.as_deref().unwrap_or("octet-stream");
            format!("{}/{}", ct.c_type, sub)
        })
        .unwrap_or_else(|| "application/octet-stream".to_string());
    let filename = name.replace(['"', '\r', '\n'], "_");

    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, ctype),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{filename}\""),
            ),
            (header::CONTENT_LENGTH, bytes.len().to_string()),
        ],
        bytes,
    )
        .into_response()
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

fn parse_rfc822_to_jmap(raw: &[u8], folder: &str, uid: u32, flags: &[String]) -> Option<Value> {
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

    // hasAttachment + real attachment metadata (name/size/type) for the reader.
    let has_attachment = !parsed.attachments.is_empty();
    let attachments = attachments_to_json(&parsed, folder, uid);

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

    Some(json!({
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
        "attachments": attachments,
        "authResults": auth_results,
        "bodyValues": Value::Object(body_values),
        "textBody": if !text_body.is_empty() {
            json!([{ "partId": "text", "type": "text/plain" }])
        } else {
            json!([])
        },
        "htmlBody": if !html_body.is_empty() {
            json!([{ "partId": "html", "type": "text/html" }])
        } else {
            json!([])
        },
    }))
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

/// RFC 2045 base64 body, wrapped at 76 columns.
fn base64_lines(data: &[u8]) -> String {
    let raw = base64::engine::general_purpose::STANDARD.encode(data);
    let mut out = String::with_capacity(raw.len() + raw.len() / 76 * 2);
    for chunk in raw.as_bytes().chunks(76) {
        out.push_str(std::str::from_utf8(chunk).unwrap_or(""));
        out.push_str("\r\n");
    }
    out
}

/// The body of a `multipart/alternative` part carrying both text and html.
fn alternative_part(boundary: &str, text: &str, html: &str) -> String {
    format!(
        "--{boundary}\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n{text}\r\n\
         --{boundary}\r\nContent-Type: text/html; charset=utf-8\r\n\r\n{html}\r\n\
         --{boundary}--\r\n"
    )
}

fn build_rfc822_from_jmap(obj: &Value, from_email: &str, attachments: &[StoredBlob]) -> Vec<u8> {
    let from_addrs = addr_list_from_value(obj.get("from"));
    let (from_name, from_addr) = from_addrs.first().map(|a| a.clone()).unwrap_or((from_email.to_string(), from_email.to_string()));
    let to_addrs = addr_list_from_value(obj.get("to"));
    let cc_addrs = addr_list_from_value(obj.get("cc"));
    let subject = obj.get("subject").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let body_val = obj.get("bodyValues").cloned().unwrap_or(Value::Null);
    let part_value = |prop: &str| -> &str {
        obj.get(prop)
            .and_then(|v| v.as_array())
            .and_then(|a| a.first())
            .and_then(|p| p.get("partId"))
            .and_then(|v| v.as_str())
            .and_then(|pid| body_val.get(pid))
            .and_then(|b| b.get("value"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
    };
    let text = part_value("textBody");
    let html = part_value("htmlBody");
    let has_html = !html.is_empty() && html != text;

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
    headers.push_str(&format!("Message-ID: <{}>\r\n", uuid::Uuid::new_v4()));
    headers.push_str("MIME-Version: 1.0\r\n");

    if attachments.is_empty() {
        if has_html {
            let boundary = format!("alt-{}", Uuid::new_v4());
            headers.push_str(&format!(
                "Content-Type: multipart/alternative; boundary=\"{boundary}\"\r\n\r\n"
            ));
            let out = format!("{headers}{}", alternative_part(&boundary, text, html));
            return out.into_bytes();
        }
        headers.push_str("Content-Type: text/plain; charset=utf-8\r\n\r\n");
        let out = format!("{headers}{text}");
        return out.into_bytes();
    }

    // multipart/mixed: the message body first, then each attachment.
    let boundary = format!("mix-{}", Uuid::new_v4());
    headers.push_str(&format!(
        "Content-Type: multipart/mixed; boundary=\"{boundary}\"\r\n\r\n"
    ));
    let mut body = String::new();
    if has_html {
        let alt = format!("alt-{}", Uuid::new_v4());
        body.push_str(&format!(
            "--{boundary}\r\nContent-Type: multipart/alternative; boundary=\"{alt}\"\r\n\r\n{}",
            alternative_part(&alt, text, html)
        ));
    } else {
        body.push_str(&format!(
            "--{boundary}\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n{text}\r\n"
        ));
    }
    for att in attachments {
        let name = sanitize_header(&att.name.replace('"', "'"));
        body.push_str(&format!(
            "--{boundary}\r\nContent-Type: {}; name=\"{name}\"\r\nContent-Transfer-Encoding: base64\r\nContent-Disposition: attachment; filename=\"{name}\"\r\n\r\n",
            att.ctype
        ));
        body.push_str(&base64_lines(&att.data));
        body.push_str("\r\n");
    }
    body.push_str(&format!("--{boundary}--\r\n"));

    format!("{headers}{body}").into_bytes()
}

/// Resolve `attachments: [{blobId,...}]` against the in-memory upload store.
fn resolve_attachments(obj: &Value) -> Result<Vec<StoredBlob>, String> {
    let mut out = Vec::new();
    if let Some(arr) = obj.get("attachments").and_then(|v| v.as_array()) {
        if arr.is_empty() {
            return Ok(out);
        }
        let store = blob_store().lock().unwrap();
        for item in arr {
            let blob_id = item.get("blobId").and_then(|v| v.as_str()).unwrap_or("");
            let blob = store
                .get(blob_id)
                .ok_or_else(|| format!("attachment {blob_id} not found (re-attach the file)"))?;
            out.push(StoredBlob {
                name: blob.name.clone(),
                ctype: blob.ctype.clone(),
                data: blob.data.clone(),
            });
        }
    }
    Ok(out)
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
            // Resolve uploaded attachment blobs before building the message so
            // a missing blob fails the create instead of silently dropping it.
            let attachments = match resolve_attachments(obj) {
                Ok(a) => a,
                Err(e) => {
                    not_created.insert(name.clone(), json!({ "type": "serverFail", "description": e }));
                    continue;
                }
            };
            let bytes = build_rfc822_from_jmap(obj, email, &attachments);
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
                            "$seen" => Some("\\Seen"),
                            "$flagged" => Some("\\Flagged"),
                            "$draft" => Some("\\Draft"),
                            _ => None,
                        };
                        if let Some(flag) = imap_flag {
                            // H3: the property name carries the flag; the
                            // boolean/null value carries add (true) vs
                            // remove (null/false).
                            let add = v.as_bool().unwrap_or(false);
                            let res = mail_imap::set_flag(
                                email.to_string(), password.to_string(), folder.to_string(), uid,
                                flag.to_string(), add,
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
    let mut used: u64 = 0;
    let folders = mail_imap::list_folders(email.to_string(), password.to_string()).await.unwrap_or_default();
    for f in folders {
        let size = mail_imap::folder_total_size(email.to_string(), password.to_string(), f.name.clone()).await.unwrap_or(0);
        used = used.saturating_add(size);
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
        Some(r) => r.get::<_, i64>(0).max(0),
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

        let text = String::from_utf8(build_rfc822_from_jmap(&obj, "me@x.local", &[])).unwrap();
        assert!(text.contains("Content-Type: multipart/alternative"));
        assert!(text.contains("plain") && text.contains("<p>rich</p>"));

        let att = vec![StoredBlob {
            name: "a.txt".into(),
            ctype: "text/plain".into(),
            data: b"data".to_vec(),
        }];
        let text = String::from_utf8(build_rfc822_from_jmap(&obj, "me@x.local", &att)).unwrap();
        assert!(text.contains("multipart/mixed"));
        assert!(text.contains("filename=\"a.txt\""));
        assert!(text.contains(&base64::engine::general_purpose::STANDARD.encode(b"data")));
        assert!(text.contains("Message-ID: <"));
    }

    #[test]
    fn resolve_attachments_rejects_missing_blob() {
        let obj = json!({ "attachments": [{ "blobId": "does-not-exist" }] });
        assert!(resolve_attachments(&obj).is_err());
        assert!(resolve_attachments(&json!({})).unwrap().is_empty());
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
        let out = parse_rfc822_to_jmap(raw, "INBOX", 7, &[]).unwrap();
        assert_eq!(out["authResults"]["spf"]["result"], "pass");
        assert_eq!(out["authResults"]["spf"]["domain"], "example.com");
        assert_eq!(out["authResults"]["dkim"]["keyBits"], 2048);
        assert_eq!(out["authResults"]["dmarc"]["result"], "pass");
        assert_eq!(out["attachments"][0]["name"], "doc.pdf");
        assert_eq!(out["attachments"][0]["type"], "application/pdf");
        assert_eq!(out["attachments"][0]["blobId"], "INBOX:7:0");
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
        let out = parse_rfc822_to_jmap(raw, "INBOX", 1, &[]).unwrap();
        assert_eq!(out["authResults"], Value::Null);
        assert_eq!(out["attachments"].as_array().unwrap().len(), 0);
    }
}