// jmap.rs — Batch 3 JMAP layer (RFC 8620/8621 subset) backed by mail_imap.
// The webmail (webmail/src/lib/jmap.ts) talks JMAP to /jmap/session and /jmap/;
// this module answers those two endpoints for accounts present in mail_users.
// Credentials arrive as HTTP Basic (email:password) — the same creds the browser
// already holds in sessionStorage — and are reused for Dovecot IMAP.

use axum::{
    body::Bytes,
    extract::Path,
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

use crate::{mail_imap, provision_db};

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

/// POST /jmap/upload/{accountId}/{name} — store an attachment. The bytes are
/// encoded into the returned blobId (u~...), so no server-side temp storage is
/// used and an upload cannot be read by another account.
pub async fn upload(headers: HeaderMap, body: Bytes) -> Response {
    if parse_basic(&headers).is_none() {
        return unauthorized();
    }
    let ctype = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("application/octet-stream")
        .to_string();
    let blob_id = upload_blob_id(&body);
    Json(json!({
        "accountId": "",
        "blobId": blob_id,
        "type": ctype,
        "size": body.len(),
    }))
    .into_response()
}

/// GET /jmap/download/{accountId}/{blobId}/{name} — return one attachment.
/// `m~` blobs re-fetch the source message and extract the MIME part; `u~`
/// blobs decode their embedded bytes.
pub async fn download(headers: HeaderMap, Path((_account, blob_id, name)): Path<(String, String, String)>) -> Response {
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

    let (bytes, ctype) = if let Some((folder, uid, part_id)) = decode_message_blob(&blob_id) {
        let raw = match mail_imap::fetch_message(email, password, folder, uid).await {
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

    let download_name = if name.trim().is_empty() { "attachment".to_string() } else { name };
    let disposition = format!(
        "attachment; filename=\"{}\"",
        download_name.replace('\\', "\\\\").replace('"', "\\\"")
    );
    let mut resp = Response::new(axum::body::Body::from(bytes));
    let h = resp.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_str(&ctype).unwrap_or(HeaderValue::from_static("application/octet-stream")));
    h.insert(header::CONTENT_DISPOSITION, HeaderValue::from_str(&disposition).unwrap_or(HeaderValue::from_static("attachment")));
    resp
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
            "Mailbox/get" => {
                let result = mailbox_get(&email, &password, &args).await;
                json!(["Mailbox/get", result, cid])
            }
            "Mailbox/set" => {
                let result = mailbox_set(&email, &password, &args).await;
                json!(["Mailbox/set", result, cid])
            }
            "Identity/get" => {
                let result = identity_get(&email);
                json!(["Identity/get", result, cid])
            }
            "Email/query" => {
                let result = email_query(&email, &password, &args).await;
                json!(["Email/query", result, cid])
            }
            "Email/get" => {
                let result = email_get(&email, &password, &args).await;
                json!(["Email/get", result, cid])
            }
            "Thread/get" => {
                let result = thread_get(&email, &password, &args).await;
                json!(["Thread/get", result, cid])
            }
            "Email/set" => {
                let result = email_set(&email, &password, &args).await;
                json!(["Email/set", result, cid])
            }
            "EmailSubmission/set" => {
                let result = email_submission_set(&email, &password, &args).await;
                json!(["EmailSubmission/set", result, cid])
            }
            "Quota/get" => {
                let result = quota_get(&email, &password, &args).await;
                json!(["Quota/get", result, cid])
            }
            "Calendar/get" | "CalendarEvent/query" | "CalendarEvent/get"
            | "CalendarEvent/set" | "AddressBook/get" | "ContactCard/query"
            | "ContactCard/get" | "ContactCard/set" => {
                let result = collab_method(&email, name, &args).await;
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
    let folders = mail_imap::list_folders(email.to_string(), password.to_string())
        .await
        .unwrap_or_default();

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

async fn email_query(email: &str, password: &str, args: &Value) -> Value {
    let (mailbox, fields, keyword) = flatten_filter(args.get("filter"));
    let folder = mailbox.unwrap_or_else(|| "INBOX".to_string());
    let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(100) as usize;
    let position = args.get("position").and_then(|v| v.as_u64()).unwrap_or(0) as usize;

    let uids = mail_imap::search_fields(
        email.to_string(),
        password.to_string(),
        folder.clone(),
        fields,
        keyword,
    )
    .await
    .unwrap_or_default();

    let total = uids.len();
    let paged: Vec<u32> = uids.into_iter().skip(position).take(limit).collect();
    let ids: Vec<String> = paged.iter().map(|uid| format!("{}:{}", folder, uid)).collect();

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
        "attachments": attachments_value,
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
    headers.push_str(&format!("Message-ID: <{}>\r\n", uuid::Uuid::new_v4()));
    headers.push_str("MIME-Version: 1.0\r\n");

    let wrap76 = |b64: &str| -> String {
        let mut out = String::new();
        for chunk in b64.as_bytes().chunks(76) {
            out.push_str(std::str::from_utf8(chunk).unwrap_or(""));
            out.push_str("\r\n");
        }
        out
    };
    let quote_name = |n: &str| n.replace('\\', "\\\\").replace('"', "\\\"");

    if atts.is_empty() {
        // Single-part (html preferred when present, else plain text).
        if let Some(html) = html {
            headers.push_str("Content-Type: text/html; charset=utf-8\r\n\r\n");
            headers.push_str(html);
        } else {
            headers.push_str("Content-Type: text/plain; charset=utf-8\r\n\r\n");
            headers.push_str(text);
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
        let b64 = base64::engine::general_purpose::STANDARD.encode(&att.data);
        out.push_str(&format!("--{mixed_boundary}\r\n"));
        out.push_str(&format!(
            "Content-Type: {}\r\nContent-Transfer-Encoding: base64\r\nContent-Disposition: attachment; filename=\"{}\"\r\n\r\n",
            att.ctype,
            quote_name(&att.name),
        ));
        out.push_str(&wrap76(&b64));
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

async fn email_submission_set(email: &str, password: &str, args: &Value) -> Value {
    let create = args.get("create").cloned().unwrap_or(Value::Null);
    let mut created = serde_json::Map::new();
    let mut not_created = serde_json::Map::new();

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

            let to = if rcpts.is_empty() { vec![email.to_string()] } else { rcpts.clone() };
            let send_res = mail_imap::send_message(email.to_string(), password.to_string(), from.to_string(), to, rfc822.clone()).await;
            if let Err(e) = send_res {
                // The draft is left in place (not appended to Sent, not deleted):
                // a suspended domain's mail is held with an explicit reason.
                not_created.insert(client_id.clone(), json!({ "type": "serverFail", "description": format!("send failed: {e}") }));
                continue;
            }

            let _ = mail_imap::append_message(email.to_string(), password.to_string(), "Sent".to_string(), rfc822.clone()).await;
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
        assert!(text.contains("Content-Transfer-Encoding: base64"));
        // Round-trip through the parser: the attachment must be listed.
        let parsed = MessageParser::default().parse(text.as_bytes()).unwrap();
        assert_eq!(parsed.attachment_count(), 1);
        let att = parsed.attachments().next().unwrap();
        assert_eq!(att.attachment_name(), Some("note.txt"));
        assert_eq!(part_body_bytes(att).unwrap(), b"ATTACH-DATA");
    }
}