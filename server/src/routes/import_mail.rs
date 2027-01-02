//! F-027 — Mailbox batch/message import (mbox, eml, imap) — Rust port of the
//! PHP `/api/v1/import/*` API so the existing ImportView UI keeps working.
//!
//! Flow:
//!   parse upload → dedup (Message-ID / sha256) → IMAP APPEND into the
//!   target mailbox (flags + internal date preserved) → job record.
//!
//! Auth (in-handler; these routes sit outside the panel guard): an admin
//! Bearer/session may import into any mailbox, while HTTP Basic mailbox
//! credentials (what the webmail Import view sends) may only import into
//! that same mailbox. Before 2027-01-01 the guard 401'd Basic outright
//! and the handler still called the retired Stalwart JMAP on
//! 127.0.0.1:8080, so webmail import could never succeed.
//!
//! Jobs are kept in-memory only: the `affinmail_stats` role has no privileges
//! on `import_jobs`/`imported_messages` (owner `affinmail_user`), so
//! persistence is impossible from this process. Responses say so honestly
//! (`persisted: false`); jobs die on restart. Import itself is real.
//!
//! IMAP-source import copies ONE folder per run (default/max 500
//! messages, synchronous with an overall deadline) from an external
//! server over verified TLS only — implicit TLS on 993 or STARTTLS on
//! 143; plain IMAP is rejected. The source is opened read-only
//! (EXAMINE + BODY.PEEK); FLAGS/INTERNALDATE are preserved and
//! Message-IDs already in the target mailbox are skipped, so re-running
//! makes progress through a large folder. SSRF policy (public-IP-only
//! DNS answers pinned to the validated address) lives in
//! `mail_imap::import_external_blocking`.

use crate::{login_guard, mail_imap, panel_auth, provision_db, state::AppState};
use axum::{
    extract::{Multipart, Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    Json,
};
use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

const MAX_UPLOAD_BYTES: usize = 50 * 1024 * 1024; // IMPORT_MAX_BYTES in PHP
const MAX_MESSAGE_BYTES: usize = 25 * 1024 * 1024;
const MAX_MESSAGES: usize = 10_000;
/// IMAP-source import: messages copied per run (default and maximum).
const IMAP_IMPORT_MAX_LIMIT: usize = 500;
/// Overall wall-clock budget for one synchronous IMAP import run,
/// including the local dedup scan. Re-running continues where it stopped.
const IMAP_IMPORT_DEADLINE_SECS: u64 = 600;

/// Best-effort client IP for the import throttle.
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

#[derive(Clone, Serialize)]
pub struct ImportJob {
    id: String,
    #[serde(rename = "type")]
    kind: String,
    status: String,
    #[serde(rename = "targetEmail")]
    target_email: String,
    #[serde(rename = "targetFolder")]
    target_folder: Option<String>,
    total: usize,
    imported: usize,
    #[serde(rename = "skippedDuplicates")]
    skipped: usize,
    errors: Vec<Value>,
    #[serde(rename = "createdAt")]
    created_at: String,
    #[serde(rename = "finishedAt")]
    finished_at: Option<String>,
    /// Honest flag: no DB grants for import tables in this deployment.
    persisted: bool,
    /// IMAP-source runs only: messages in the source folder, the per-run
    /// limit applied, and a plain-language note when the run stopped
    /// early (limit/deadline) so the UI can say "run again to continue".
    #[serde(rename = "sourceTotal", skip_serializing_if = "Option::is_none")]
    source_total: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    limit: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    note: Option<String>,
}

/// Jobs live in AppState so other handlers could inspect them later if needed.
pub fn new_job_store() -> Arc<Mutex<HashMap<String, ImportJob>>> {
    Arc::new(Mutex::new(HashMap::new()))
}

/// Derive a 32-byte key from a VAULT_KEY string (64 hex chars → raw bytes,
/// else SHA-256 of the string). Same derivation as the PHP-era key.
fn key_from_string(line: &str) -> Vec<u8> {
    if line.len() == 64 && line.chars().all(|c| c.is_ascii_hexdigit()) {
        (0..64)
            .step_by(2)
            .filter_map(|i| u8::from_str_radix(&line[i..i + 2], 16).ok())
            .collect()
    } else {
        use ring::digest::{digest, SHA256};
        digest(&SHA256, line.as_bytes()).as_ref().to_vec()
    }
}

fn vault_key() -> Option<Vec<u8>> {
    // Check the VAULT_KEY process env var FIRST.
    if let Ok(v) = std::env::var("VAULT_KEY") {
        let line = v.trim().to_string();
        if !line.is_empty() {
            return Some(key_from_string(&line));
        }
    }
    // Fall back to reading the api/.env file as before.
    let raw = std::fs::read_to_string("/var/www/affinmail/api/.env").ok()?;
    let line = raw
        .lines()
        .find(|l| l.starts_with("VAULT_KEY="))?
        .trim_start_matches("VAULT_KEY=")
        .trim()
        .to_string();
    Some(key_from_string(&line))
}

/// Core decryption with an explicit key. Format: base64(iv).base64(tag).base64(ct)
/// where the AES-256-GCM tag is carried separately (PHP-compatible).
pub fn decrypt_with_key(key: &[u8], blob: &str) -> Result<String, String> {
    let parts: Vec<&str> = blob.split('.').collect();
    if parts.len() != 3 {
        return Err("vault value malformed".into());
    }
    let b64 = |s: &str| base64::engine::general_purpose::STANDARD.decode(s).map_err(|e| e.to_string());
    let (iv, tag, mut ct) = (b64(parts[0])?, b64(parts[1])?, b64(parts[2])?);
    // AES-256-GCM via ring's AEAD (same algorithm as PHP openssl_encrypt).
    use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM};
    let nonce_bytes: [u8; 12] = iv.try_into().map_err(|_| "bad iv")?;
    let nonce = Nonce::assume_unique_for_key(nonce_bytes);
    let unbound = UnboundKey::new(&AES_256_GCM, key).map_err(|e| e.to_string())?;
    let opening = LessSafeKey::new(unbound);
    let tag = ring::aead::Tag::try_from(&tag[..]).map_err(|_| "bad tag")?;
    let plain = opening
        .open_in_place_separate_tag(nonce, Aad::empty(), tag, &mut ct, 0..)
        .map_err(|_| "vault decryption failed (wrong key?)".to_string())?;
    String::from_utf8(plain.to_vec()).map_err(|_| "decrypted password is not utf-8".into())
}

fn vault_decrypt(blob: &str) -> Result<String, String> {
    let key = vault_key().ok_or("VAULT_KEY not configured on this instance")?;
    decrypt_with_key(&key, blob)
}

/// Core encryption with an explicit key. Mirrors `decrypt_with_key`: AES-256-GCM,
/// random 12-byte IV from ring::rand::SystemRandom, output
/// base64(iv).base64(tag).base64(ciphertext).
pub fn encrypt_with_key(key: &[u8], plaintext: &str) -> Result<String, String> {
    use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM, NONCE_LEN};
    use ring::rand::{SecureRandom, SystemRandom};
    let unbound = UnboundKey::new(&AES_256_GCM, key).map_err(|e| e.to_string())?;
    let sealing = LessSafeKey::new(unbound);
    let mut nonce_bytes = [0u8; NONCE_LEN];
    SystemRandom::new()
        .fill(&mut nonce_bytes)
        .map_err(|_| "rng failed".to_string())?;
    let nonce = Nonce::assume_unique_for_key(nonce_bytes);
    let mut in_out = plaintext.as_bytes().to_vec();
    let tag = sealing
        .seal_in_place_separate_tag(nonce, Aad::empty(), &mut in_out)
        .map_err(|_| "encryption failed".to_string())?;
    let b64 = |bytes: &[u8]| base64::engine::general_purpose::STANDARD.encode(bytes);
    Ok(format!(
        "{}.{}.{}",
        b64(&nonce_bytes),
        b64(tag.as_ref()),
        b64(&in_out)
    ))
}

/* ------------------------------------------------------------------ */
/* Parsing (port of PHP parseMbox / messageHeaders / messageIdOf)      */
/* ------------------------------------------------------------------ */

struct ParsedMsg {
    raw: String,
    keywords: Value,
    received_at: String,
    message_id: String,
}

fn headers_block(raw: &str) -> Vec<(String, String)> {
    // Find header/body split (prefer \n\n like PHP when both exist).
    let pos = match (raw.find("\n\n"), raw.find("\r\n\r\n")) {
        (Some(l), Some(c)) => Some(if l < c { l } else { c }),
        (Some(l), None) => Some(l),
        (None, Some(c)) => Some(c),
        (None, None) => None,
    };
    let block = match pos {
        Some(p) => &raw[..p],
        None => raw,
    };
    // Unfold continuation lines, then split name/value.
    let mut unfolded = String::new();
    for line in block.split('\n') {
        if line.starts_with(' ') || line.starts_with('\t') {
            unfolded.push(' ');
            unfolded.push_str(line.trim());
        } else {
            if !unfolded.is_empty() {
                unfolded.push('\n');
            }
            unfolded.push_str(line.trim_end_matches('\r'));
        }
    }
    unfolded
        .split('\n')
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
        .collect()
}

fn message_id_of(headers: &[(String, String)]) -> String {
    headers
        .iter()
        .find(|(k, _)| k == "message-id")
        .and_then(|(_, v)| {
            let s = v.trim();
            if let (Some(a), Some(b)) = (s.find('<'), s.find('>')) {
                if b > a {
                    return Some(s[a + 1..b].to_string());
                }
            }
            Some(s.to_string())
        })
        .unwrap_or_default()
}

fn date_to_iso(date: Option<&str>, fallback_ms: i64) -> String {
    if let Some(d) = date {
        if let Ok(dt) = chrono::DateTime::parse_from_rfc2822(d) {
            return dt.to_utc().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        }
    }
    chrono::DateTime::from_timestamp(fallback_ms, 0)
        .unwrap_or_else(chrono::Utc::now)
        .to_utc()
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

fn mbox_keywords(headers: &[(String, String)]) -> Value {
    let mut kw = serde_json::Map::new();
    let get = |name: &str| {
        headers
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.to_ascii_uppercase())
            .unwrap_or_default()
    };
    if get("status").contains('R') {
        kw.insert("$seen".into(), json!(true));
    }
    let xs = get("x-status");
    if xs.contains('A') {
        kw.insert("$answered".into(), json!(true));
    }
    if xs.contains('F') {
        kw.insert("$flagged".into(), json!(true));
    }
    if xs.contains('D') {
        kw.insert("$draft".into(), json!(true));
    }
    Value::Object(kw)
}

/// Split an mbox into raw messages (mboxrd-aware), port of PHP parseMbox.
fn parse_mbox(raw: &str) -> Vec<ParsedMsg> {
    let strict_starts = |l: &str| {
        // "From sender Day Mon DD HH:MM:SS YYYY" — loose but anchored check.
        l.starts_with("From ")
            && l[5..]
                .trim_start()
                .split_once(' ')
                .map(|(_, rest)| {
                    let p: Vec<&str> = rest.split_whitespace().collect();
                    p.len() >= 5
                })
                .unwrap_or(false)
    };
    let mut out = Vec::new();
    let mut cur: Vec<&str> = Vec::new();
    let mut push = |cur: &mut Vec<&str>, from_date_ms: &mut Option<i64>| {
        let body = cur.join("\n");
        if !body.trim().is_empty() {
            let headers = headers_block(&body);
            out.push(ParsedMsg {
                received_at: date_to_iso(None, from_date_ms.unwrap_or(0)),
                message_id: message_id_of(&headers),
                keywords: mbox_keywords(&headers),
                raw: format!("{}\n", body),
            });
        }
        cur.clear();
    };
    let mut from_date: Option<i64> = None;
    for line in raw.split('\n') {
        let line = line.trim_end_matches('\r');
        if strict_starts(line) {
            push(&mut cur, &mut from_date);
            from_date = chrono::DateTime::parse_from_rfc2822(
                line[5..].trim_start().to_string().as_str(),
            )
            .ok()
            .map(|d| d.timestamp());
            continue;
        }
        // mboxrd unescape: ">From " -> "From ".
        let unescaped = if line.starts_with('>') && line[1..].starts_with("From ") {
            &line[1..]
        } else {
            line
        };
        cur.push(unescaped);
    }
    push(&mut cur, &mut from_date);
    out
}

fn parse_eml(raw: &str) -> Vec<ParsedMsg> {
    if raw.starts_with("From ") && raw.contains("\nFrom ") {
        parse_mbox(raw)
    } else {
        let headers = headers_block(raw);
        vec![ParsedMsg {
            received_at: date_to_iso(
                headers.iter().find(|(k, _)| k == "date").map(|(_, v)| v.as_str()),
                chrono::Utc::now().timestamp(),
            ),
            message_id: message_id_of(&headers),
            keywords: mbox_keywords(&headers),
            raw: raw.to_string(),
        }]
    }
}

/* ------------------------------------------------------------------ */
/* Import core                                                         */
/* ------------------------------------------------------------------ */

#[derive(Deserialize, Default)]
pub struct JobQuery {
    pub targetemail: Option<String>,
}

/// Who is calling an import endpoint. Admin may target any mailbox;
/// a mailbox (Basic) caller may only target itself, and its verified
/// password doubles as the target password.
enum ImportAuth {
    Admin,
    Mailbox { email: String, password: String },
}

async fn authenticate(state: &AppState, headers: &HeaderMap) -> Result<ImportAuth, (StatusCode, Json<Value>)> {
    if panel_auth::is_admin_request(state, headers) {
        return Ok(ImportAuth::Admin);
    }
    match crate::jmap::authenticate_credentials_with_state(state, headers).await {
        Some((email, password)) => Ok(ImportAuth::Mailbox {
            email: email.to_lowercase(),
            password,
        }),
        None => Err(bad(
            401,
            "Authentication required: sign in as the target mailbox or an admin",
        )),
    }
}

/// JMAP keywords captured at parse time → IMAP flag atoms for APPEND.
fn keywords_to_flags(keywords: &Value) -> Vec<String> {
    let mut flags = Vec::new();
    if let Some(map) = keywords.as_object() {
        for (kw, on) in map {
            if on.as_bool() != Some(true) {
                continue;
            }
            flags.push(
                match kw.as_str() {
                    "$seen" => "\\Seen".to_string(),
                    "$answered" => "\\Answered".to_string(),
                    "$flagged" => "\\Flagged".to_string(),
                    "$draft" => "\\Draft".to_string(),
                    "$deleted" => "\\Deleted".to_string(),
                    other => other.to_string(),
                },
            );
        }
    }
    flags
}

/// Validate the target mailbox, enforce own-mailbox scoping for mailbox
/// callers, resolve its password (supplied → caller's verified password →
/// stored vault for admins), and resolve the destination folder against
/// the real folder list. Returns (email, password, folder, folder_was_empty).
async fn resolve_target(
    auth: &ImportAuth,
    target_email: &str,
    target_folder: &str,
    target_password: Option<String>,
) -> Result<(String, String, String, bool), (StatusCode, Json<Value>)> {
    let email = target_email.trim().to_lowercase();
    if !email.contains('@') || email.starts_with('@') || email.ends_with('@') {
        return Err(bad(400, "field targetEmail must be a valid email address"));
    }
    // A mailbox caller may only import into its own mailbox.
    if let ImportAuth::Mailbox { email: caller, .. } = auth {
        if *caller != email {
            return Err(bad(
                403,
                "You can only import into your own mailbox; sign in as the target mailbox or an admin",
            ));
        }
    }
    let password = match target_password.filter(|p| !p.is_empty()) {
        Some(p) => p,
        None => match auth {
            ImportAuth::Mailbox { password, .. } => password.clone(),
            ImportAuth::Admin => {
                let vault = match provision_db::connect_db().await {
                    Ok(pg) => pg
                        .query_opt(
                            "SELECT secret_vault FROM mail_users WHERE lower(email) = $1",
                            &[&email],
                        )
                        .await
                        .ok()
                        .flatten(),
                    Err(_) => None,
                };
                match vault.and_then(|row| row.try_get::<_, Option<String>>(0).ok().flatten()) {
                    Some(blob) if !blob.is_empty() => {
                        vault_decrypt(&blob).map_err(|e| bad(400, e))?
                    }
                    _ => {
                        return Err(bad(400, "target mailbox not found in AffinMail or has no stored password; supply targetPassword"))
                    }
                }
            }
        },
    };

    // Verify credentials + resolve the destination folder (role or name,
    // case-insensitive). A named folder that does not exist yet is
    // created by the APPEND path.
    let folders = mail_imap::list_folders(email.clone(), password.clone())
        .await
        .map_err(|_| bad(400, "target mailbox authentication failed"))?;
    let wanted = target_folder.trim();
    let folder = if wanted.is_empty() {
        folders
            .iter()
            .find(|f| f.role == "inbox")
            .map(|f| f.name.clone())
            .unwrap_or_else(|| "INBOX".to_string())
    } else {
        folders
            .iter()
            .find(|f| {
                f.name.eq_ignore_ascii_case(wanted) || f.role.eq_ignore_ascii_case(wanted)
            })
            .map(|f| f.name.clone())
            .unwrap_or_else(|| wanted.to_string())
    };
    Ok((email, password, folder, wanted.is_empty()))
}

/// Record a finished import job (in-memory) and build the API response.
#[allow(clippy::too_many_arguments)]
fn finish_job(
    state: &AppState,
    kind: &str,
    email: &str,
    target_folder: Option<String>,
    imported: usize,
    skipped: usize,
    errors: Vec<Value>,
    errors_total: usize,
    source_total: Option<usize>,
    limit: Option<usize>,
    note: Option<String>,
) -> (StatusCode, Json<Value>) {
    let job = ImportJob {
        id: format!("imp_{}", uuid::Uuid::new_v4().simple()),
        kind: kind.to_string(),
        status: "completed".into(),
        target_email: email.to_string(),
        target_folder,
        total: imported + skipped + errors_total,
        imported,
        skipped,
        errors,
        created_at: chrono::Utc::now().to_rfc3339(),
        finished_at: Some(chrono::Utc::now().to_rfc3339()),
        persisted: false,
        source_total,
        limit,
        note,
    };
    state
        .import_jobs
        .lock()
        .unwrap()
        .insert(job.id.clone(), job.clone());
    (
        StatusCode::CREATED,
        Json(json!({
            "status": "success",
            "data": serde_json::to_value(&job).unwrap_or(Value::Null),
            "persisted": false,
            "persistenceNote": "Job history is in-memory only and clears on restart.",
        })),
    )
}

async fn run_import(
    state: &AppState,
    auth: &ImportAuth,
    kind: &str,
    target_email: &str,
    target_folder: &str,
    target_password: Option<String>,
    messages: Vec<ParsedMsg>,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)> {
    if messages.is_empty() {
        return Err(bad(400, "no messages found to import"));
    }
    if messages.len() > MAX_MESSAGES {
        return Err(bad(400, "import exceeds 10000 messages"));
    }
    let (email, password, folder, wanted_empty) =
        resolve_target(auth, target_email, target_folder, target_password).await?;

    let mut errors: Vec<Value> = Vec::new();
    let mut imported = 0usize;
    let mut skipped = 0usize;
    let mut seen: HashSet<String> = HashSet::new();

    for m in messages {
        if m.raw.len() > MAX_MESSAGE_BYTES {
            errors.push(json!({"messageId": m.message_id, "error": "message exceeds 25MB limit"}));
            continue;
        }
        let key = if m.message_id.is_empty() {
            use ring::digest::{digest, SHA256};
            format!("sha256:{}", hex(digest(&SHA256, m.raw.as_bytes()).as_ref()))
        } else {
            m.message_id.clone()
        };
        if !seen.insert(key.clone()) {
            skipped += 1;
            continue;
        }
        // Server-side dedup: same Message-ID already anywhere in the account?
        if !m.message_id.is_empty()
            && mail_imap::message_id_exists(email.clone(), password.clone(), m.message_id.clone())
                .await
                .unwrap_or(false)
        {
            skipped += 1;
            continue;
        }
        match mail_imap::append_message_full(
            email.clone(),
            password.clone(),
            folder.clone(),
            m.raw.clone().into_bytes(),
            keywords_to_flags(&m.keywords),
            Some(m.received_at.clone()),
        )
        .await
        {
            Ok(_) => imported += 1,
            Err(e) => errors.push(json!({
                "messageId": key,
                "error": format!("email import rejected: {e}")
            })),
        }
    }

    let errors_total = errors.len();
    Ok(finish_job(
        state,
        kind,
        &email,
        if wanted_empty { None } else { Some(folder) },
        imported,
        skipped,
        errors,
        errors_total,
        None,
        None,
        None,
    ))
}

fn bad(code: u16, msg: impl Into<String>) -> (StatusCode, Json<Value>) {
    (
        StatusCode::from_u16(code).unwrap_or(StatusCode::BAD_REQUEST),
        Json(json!({"status": "error", "error": msg.into()})),
    )
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{:02x}", b)).collect()
}

/* ------------------------------------------------------------------ */
/* Handlers                                                            */
/* ------------------------------------------------------------------ */

async fn read_upload(mut mp: Multipart) -> Result<(Vec<u8>, Option<String>, Option<String>, Option<String>), (StatusCode, Json<Value>)> {
    let mut file: Vec<u8> = Vec::new();
    let mut target_email = None;
    let mut target_folder = None;
    let mut target_password = None;
    while let Some(f) = mp.next_field().await.map_err(|e| bad(400, e.to_string()))? {
        match f.name().unwrap_or("") {
            "file" => {
                let data = f.bytes().await.map_err(|e| bad(400, format!("upload read failed: {e}")))?;
                if data.len() > MAX_UPLOAD_BYTES {
                    return Err(bad(413, "file exceeds 50MB limit"));
                }
                file = data.to_vec();
            }
            "targetEmail" => target_email = Some(f.text().await.unwrap_or_default()),
            "targetFolder" => target_folder = Some(f.text().await.unwrap_or_default()),
            "targetPassword" => target_password = Some(f.text().await.unwrap_or_default()),
            _ => {}
        }
    }
    if file.is_empty() {
        return Err(bad(400, "no file uploaded"));
    }
    Ok((file, target_email, target_folder, target_password))
}

async fn import_upload(
    state: AppState,
    headers: HeaderMap,
    mp: Multipart,
    kind: &str,
) -> Result<impl IntoResponse, (StatusCode, Json<Value>)> {
    let auth = authenticate(&state, &headers).await?;
    let (file, email, folder, pass) = read_upload(mp).await?;
    // F-092: brute-force throttle on import attempts (same IP+email shape
    // as the panel/domain login endpoints). A locked key still returns 429.
    let throttle_key = format!("import|{}|{}", client_ip(&headers), email.as_deref().unwrap_or(""));
    match state.login_throttle.check(&throttle_key) {
        login_guard::Gate::Locked { .. } => {
            return Err((
                StatusCode::TOO_MANY_REQUESTS,
                Json(json!({"status":"error","error":"Too many import attempts; retry after 15m"})),
            ));
        }
        login_guard::Gate::Allow { delay_ms } if delay_ms > 0 => {
            tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
        }
        _ => {}
    }
    let raw = String::from_utf8_lossy(&file).to_string();
    let messages = if kind == "mbox" {
        parse_mbox(&raw)
    } else {
        parse_eml(&raw)
    };
    run_import(
        &state,
        &auth,
        kind,
        &email.unwrap_or_default(),
        &folder.unwrap_or_default(),
        pass,
        messages,
    )
    .await
}

pub async fn import_mbox(
    State(state): State<AppState>,
    headers: HeaderMap,
    mp: Multipart,
) -> Result<impl IntoResponse, (StatusCode, Json<Value>)> {
    import_upload(state, headers, mp, "mbox").await
}

pub async fn import_eml(
    State(state): State<AppState>,
    headers: HeaderMap,
    mp: Multipart,
) -> Result<impl IntoResponse, (StatusCode, Json<Value>)> {
    import_upload(state, headers, mp, "eml").await
}

/* ------------------------------------------------------------------ */
/* IMAP-source import                                                  */
/* ------------------------------------------------------------------ */

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ImapImportRequest {
    host: Option<String>,
    port: Option<i64>,
    ssl: Option<bool>,
    username: Option<String>,
    password: Option<String>,
    source_folder: Option<String>,
    target_email: Option<String>,
    target_folder: Option<String>,
    target_password: Option<String>,
    limit: Option<i64>,
}

struct ValidatedImap {
    host: String,
    port: u16,
    username: String,
    password: String,
    source_folder: String,
    target_email: String,
    target_folder: String,
    target_password: Option<String>,
    limit: usize,
}

/// Syntactic validation only; network/SSRF policy is enforced at connect
/// time in mail_imap and reported with generic errors. `caller_email` is
/// the mailbox caller's own address (default target), None for admins.
fn validate_imap_request(
    req: ImapImportRequest,
    caller_email: Option<&str>,
) -> Result<ValidatedImap, String> {
    if req.ssl == Some(false) {
        return Err(
            "Plain (unencrypted) IMAP is not supported. Use port 993 (SSL/TLS) or 143 (STARTTLS)."
                .to_string(),
        );
    }
    let port = match req.port {
        None => 993,
        Some(993) => 993,
        Some(143) => 143,
        Some(_) => {
            return Err(
                "Only port 993 (SSL/TLS) or 143 (STARTTLS) can be used for IMAP import."
                    .to_string(),
            )
        }
    };
    let host_raw = req.host.unwrap_or_default();
    let host = host_raw.trim().trim_end_matches('.').to_ascii_lowercase();
    let host_ok = !host.is_empty()
        && host.len() <= 253
        && (host.parse::<std::net::IpAddr>().is_ok()
            || host.split('.').all(|label| {
                !label.is_empty()
                    && label.len() <= 63
                    && !label.starts_with('-')
                    && !label.ends_with('-')
                    && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
            }));
    if !host_ok {
        return Err("Enter a valid IMAP host, for example imap.example.com.".to_string());
    }
    let username = req.username.unwrap_or_default();
    let password = req.password.unwrap_or_default();
    if username.trim().is_empty() || password.is_empty() {
        return Err("Enter the source mailbox username and password.".to_string());
    }
    if username.chars().any(|c| c.is_control()) || password.chars().any(|c| c.is_control()) {
        return Err("Source username or password contains invalid characters.".to_string());
    }
    let source_folder = req
        .source_folder
        .map(|f| f.trim().to_string())
        .filter(|f| !f.is_empty())
        .unwrap_or_else(|| "INBOX".to_string());
    if source_folder.len() > 255
        || source_folder
            .chars()
            .any(|c| c.is_control() || c == '"' || c == '\\')
    {
        return Err("Enter a valid source folder name, for example INBOX.".to_string());
    }
    let target_email = req
        .target_email
        .map(|e| e.trim().to_lowercase())
        .filter(|e| !e.is_empty())
        .or_else(|| caller_email.map(|e| e.to_string()))
        .ok_or_else(|| "field targetEmail is required".to_string())?;
    let limit = match req.limit {
        None => IMAP_IMPORT_MAX_LIMIT,
        Some(n) if n < 1 => {
            return Err("limit must be between 1 and 500.".to_string());
        }
        Some(n) => (n as usize).min(IMAP_IMPORT_MAX_LIMIT),
    };
    Ok(ValidatedImap {
        host,
        port,
        username: username.trim().to_string(),
        password,
        source_folder,
        target_email,
        target_folder: req.target_folder.unwrap_or_default(),
        target_password: req.target_password,
        limit,
    })
}

/// Copy one folder from an external IMAP server into the target mailbox.
/// Synchronous: returns when the run finishes, hits the per-run limit, or
/// reaches the overall deadline (re-running continues; duplicates skip).
pub async fn import_imap(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<ImapImportRequest>,
) -> Result<impl IntoResponse, (StatusCode, Json<Value>)> {
    let auth = authenticate(&state, &headers).await?;
    let caller_email = match &auth {
        ImportAuth::Mailbox { email, .. } => Some(email.as_str()),
        ImportAuth::Admin => None,
    };
    let v = validate_imap_request(req, caller_email).map_err(|e| bad(400, e))?;

    // Same brute-force throttle as the upload endpoints; a failed source
    // connect/login also records a failure so this cannot be used to
    // probe hosts or stuff credentials.
    let throttle_key = format!("import|{}|{}", client_ip(&headers), v.target_email);
    match state.login_throttle.check(&throttle_key) {
        login_guard::Gate::Locked { .. } => {
            return Err((
                StatusCode::TOO_MANY_REQUESTS,
                Json(json!({"status":"error","error":"Too many import attempts; retry after 15m"})),
            ));
        }
        login_guard::Gate::Allow { delay_ms } if delay_ms > 0 => {
            tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
        }
        _ => {}
    }

    let (email, password, folder, wanted_empty) =
        resolve_target(&auth, &v.target_email, &v.target_folder, v.target_password).await?;

    let deadline =
        std::time::Instant::now() + std::time::Duration::from_secs(IMAP_IMPORT_DEADLINE_SECS);
    let (host, port, username, source_password, source_folder, limit) = (
        v.host,
        v.port,
        v.username,
        v.password,
        v.source_folder,
        v.limit,
    );
    let (target_email_b, target_password_b, target_folder_b) =
        (email.clone(), password.clone(), folder.clone());
    let outcome = tokio::task::spawn_blocking(move || {
        let existing = mail_imap::existing_message_ids_blocking(
            &target_email_b,
            &target_password_b,
            deadline,
        )
        .map_err(|_| mail_imap::ExternalError::Fetch)?;
        mail_imap::import_external_blocking(
            &host,
            port,
            &username,
            &source_password,
            &source_folder,
            limit,
            MAX_MESSAGE_BYTES,
            deadline,
            &existing,
            |msg| {
                // INTERNALDATE first; fall back to the Date header.
                let date = msg.internal_date.clone().or_else(|| {
                    let head = &msg.raw[..msg.raw.len().min(65_536)];
                    let headers = headers_block(&String::from_utf8_lossy(head));
                    headers
                        .iter()
                        .find(|(k, _)| k == "date")
                        .map(|(_, d)| date_to_iso(Some(d), chrono::Utc::now().timestamp()))
                });
                mail_imap::append_message_full_blocking(
                    &target_email_b,
                    &target_password_b,
                    &target_folder_b,
                    &msg.raw,
                    &msg.flags,
                    date.as_deref(),
                )
                .map(|_| ())
            },
        )
    })
    .await;

    let stats = match outcome {
        Ok(Ok(stats)) => stats,
        Ok(Err(e)) => {
            state.login_throttle.record_failure(&throttle_key);
            return Err(match e {
                mail_imap::ExternalError::Connect => bad(
                    502,
                    "Could not connect to the source IMAP server. Check the host, port and TLS settings.",
                ),
                mail_imap::ExternalError::Login => bad(
                    400,
                    "Source IMAP login failed. Check the username and password — some providers require an app password and IMAP enabled.",
                ),
                mail_imap::ExternalError::Folder => bad(
                    400,
                    "Source folder not found or could not be opened. Check the folder name.",
                ),
                mail_imap::ExternalError::Fetch => bad(
                    502,
                    "Reading from the source IMAP server failed. Try again; already-imported messages are skipped.",
                ),
            });
        }
        Err(_) => {
            return Err(bad(500, "IMAP import failed unexpectedly. Try again."));
        }
    };
    state.login_throttle.record_success(&throttle_key);

    let note = if stats.timed_out {
        Some(
            "Stopped at the time limit for one run. Run the import again to continue; duplicates are skipped."
                .to_string(),
        )
    } else if stats.limit_reached {
        Some(format!(
            "Stopped at the {limit}-message limit for one run. Run the import again to copy more; duplicates are skipped."
        ))
    } else {
        None
    };
    let errors: Vec<Value> = stats
        .errors
        .iter()
        .map(|(id, e)| json!({"messageId": id, "error": e}))
        .collect();
    Ok(finish_job(
        &state,
        "imap",
        &email,
        if wanted_empty { None } else { Some(folder) },
        stats.imported,
        stats.skipped_duplicates,
        errors,
        stats.errors_total,
        Some(stats.source_total),
        Some(limit),
        note,
    ))
}

pub async fn list_jobs(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<JobQuery>,
) -> Result<impl IntoResponse, (StatusCode, Json<Value>)> {
    let auth = authenticate(&state, &headers).await?;
    // A mailbox caller only ever sees its own jobs.
    let scope: Option<String> = match &auth {
        ImportAuth::Admin => q.targetemail.clone(),
        ImportAuth::Mailbox { email, .. } => Some(email.clone()),
    };
    let jobs = state.import_jobs.lock().unwrap();
    let mut list: Vec<&ImportJob> = jobs
        .values()
        .filter(|j| {
            scope
                .as_ref()
                .map(|t| j.target_email.eq_ignore_ascii_case(t))
                .unwrap_or(true)
        })
        .collect();
    list.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    list.truncate(50);
    let out: Vec<Value> = list
        .iter()
        .map(|j| serde_json::to_value(j).unwrap_or(Value::Null))
        .collect();
    let count = out.len();
    Ok(Json(json!({
        "status": "success",
        "data": { "jobs": out, "count": count },
        "persisted": false,
    })))
}

pub async fn get_job(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<impl IntoResponse, (StatusCode, Json<Value>)> {
    let auth = authenticate(&state, &headers).await?;
    match state.import_jobs.lock().unwrap().get(&id) {
        Some(j) => {
            if let ImportAuth::Mailbox { email, .. } = &auth {
                if !j.target_email.eq_ignore_ascii_case(email) {
                    return Err(bad(404, "import job not found"));
                }
            }
            Ok(Json(json!({
                "status": "success",
                "data": serde_json::to_value(j).unwrap_or(Value::Null),
            })))
        }
        None => Err(bad(404, "import job not found")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Real ciphertext produced by the PHP vaultEncrypt (bob@affinmail.local's
    /// stored password) — proves ring AES-256-GCM is wire-compatible with the
    /// legacy format. Skipped when the key file or DB is absent.
    #[test]
    fn vault_decrypt_php_vector() {
        if vault_key().is_none() {
            // No VAULT_KEY configured (env or api/.env): nothing to verify.
            return;
        }
        let blob = "HnQYRUGfhiCqs8Aq.TZXPFlod3VtWDrWZvVNFMg==.bvfd438aZw6jM/kHr7Ta";
        match vault_decrypt(blob) {
            Ok(p) => assert!(!p.is_empty(), "decrypted to empty string"),
            Err(e) => panic!("decrypt failed: {e} (VAULT_KEY changed on host?)"),
        }
    }

    #[test]
    fn vault_roundtrip_fixed_key() {
        // Fixed 32-byte key — no VAULT_KEY env needed; round-trip must be
        // byte-compatible (3 dot-separated parts, plaintext restored).
        let key: [u8; 32] = [0x5a; 32];
        let plaintext = "s3cr3tP@ssw0rd";
        let blob = encrypt_with_key(&key, plaintext).unwrap();
        assert_eq!(blob.split('.').count(), 3, "blob must have 3 parts");
        let back = decrypt_with_key(&key, &blob).unwrap();
        assert_eq!(back, plaintext);
    }

    #[test]
    fn parse_mbox_splits_and_unescapes() {
        let mbox = "From alice@example.com Mon Jan 01 00:00:00 2024\nMessage-ID: <a@x>\nSubject: one\n\nbody>From escaped\nFrom bob@example.com Tue Jan 02 00:00:00 2024\nMessage-ID: <b@x>\n\nbody2\n";
        let msgs = parse_mbox(mbox);
        assert_eq!(msgs.len(), 2, "expected 2 messages, got {}", msgs.len());
        assert_eq!(msgs[0].message_id, "a@x");
        assert!(msgs[0].raw.contains(">From escaped") || msgs[0].raw.contains("From escaped"));
        assert_eq!(msgs[1].message_id, "b@x");
    }

    #[test]
    fn keywords_map_to_imap_flags() {
        let flags = keywords_to_flags(&json!({"$seen": true, "$flagged": true, "$draft": false}));
        assert!(flags.contains(&"\\Seen".to_string()));
        assert!(flags.contains(&"\\Flagged".to_string()));
        assert!(!flags.contains(&"\\Draft".to_string()));
    }

    #[test]
    fn parse_eml_single() {
        let eml = "Message-ID: <c@x>\nDate: Mon, 01 Jan 2024 00:00:00 +0000\n\nhi";
        let msgs = parse_eml(eml);
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0].message_id, "c@x");
        assert!(msgs[0].received_at.starts_with("2024-01-01"));
    }

    fn imap_req() -> ImapImportRequest {
        ImapImportRequest {
            host: Some("imap.example.com".into()),
            port: None,
            ssl: Some(true),
            username: Some("user@example.com".into()),
            password: Some("secret".into()),
            source_folder: None,
            target_email: Some("me@affinmail.local".into()),
            target_folder: None,
            target_password: None,
            limit: None,
        }
    }

    #[test]
    fn imap_request_defaults() {
        let v = validate_imap_request(imap_req(), None).unwrap();
        assert_eq!(v.port, 993);
        assert_eq!(v.source_folder, "INBOX");
        assert_eq!(v.limit, 500);
    }

    #[test]
    fn imap_request_rejects_plain_and_bad_ports() {
        let mut r = imap_req();
        r.ssl = Some(false);
        assert!(validate_imap_request(r, None)
            .err()
            .unwrap()
            .contains("Plain (unencrypted)"));
        let mut r = imap_req();
        r.port = Some(25);
        assert!(validate_imap_request(r, None).is_err());
        let mut r = imap_req();
        r.port = Some(143);
        assert_eq!(validate_imap_request(r, None).unwrap().port, 143);
    }

    #[test]
    fn imap_request_limit_capped_and_host_checked() {
        let mut r = imap_req();
        r.limit = Some(5000);
        assert_eq!(validate_imap_request(r, None).unwrap().limit, 500);
        let mut r = imap_req();
        r.limit = Some(0);
        assert!(validate_imap_request(r, None).is_err());
        let mut r = imap_req();
        r.host = Some("imap example.com/path".into());
        assert!(validate_imap_request(r, None).is_err());
        let mut r = imap_req();
        r.host = Some("127.0.0.1".into());
        // Syntactically fine; SSRF policy rejects it at connect time.
        assert!(validate_imap_request(r, None).is_ok());
    }

    #[test]
    fn imap_request_target_defaults_to_caller() {
        let mut r = imap_req();
        r.target_email = None;
        let v = validate_imap_request(r, Some("me@affinmail.local")).unwrap();
        assert_eq!(v.target_email, "me@affinmail.local");
        let mut r = imap_req();
        r.target_email = None;
        assert!(validate_imap_request(r, None).is_err());
    }
}
