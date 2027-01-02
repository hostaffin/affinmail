// mail_imap.rs — Batch 3 plumbing: IMAP (Dovecot) + SMTP submission (Postfix)
// for the Postfix/Dovecot/Rspamd stack. IMAP sessions are pooled per mailbox
// (see `checkout`): a Dovecot LOGIN runs bcrypt (~60ms here, far more under
// load) and the webmail's first load used to pay it ~15 times. Blocking
// imap/native-tls calls are wrapped in spawn_blocking.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use tokio::task;

#[derive(Debug, Clone)]
pub struct FolderEntry {
    pub name: String,
    pub role: String,
}

#[derive(Debug, Clone)]
pub struct MessageSummary {
    pub uid: u32,
    pub flags: Vec<String>,
    pub from: String,
    pub to: String,
    pub subject: String,
    pub date: String,
    pub size: u32,
    /// Spam score header (e.g. X-Spam-Score) when the message carries one,
    /// otherwise None.
    pub spam_score: Option<String>,
}

type ImapSession = imap::Session<native_tls::TlsStream<TcpStream>>;

// H1: owns the session and logs out on drop, so every early `?` return still
// closes the connection (LOGOUT). Deref lets call sites use it as a session.
struct SessionGuard(Option<ImapSession>);

impl SessionGuard {
    fn new(s: ImapSession) -> Self {
        SessionGuard(Some(s))
    }
}

fn imap_mailbox_ok(folder: &str) -> bool {
    !folder.is_empty()
        && folder.len() <= 255
        && folder.chars().all(|c| !c.is_control() && c != '\\' && c != '"')
}

impl std::ops::Deref for SessionGuard {
    type Target = ImapSession;
    fn deref(&self) -> &Self::Target {
        self.0.as_ref().expect("session present")
    }
}

impl std::ops::DerefMut for SessionGuard {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.0.as_mut().expect("session present")
    }
}

impl Drop for SessionGuard {
    fn drop(&mut self) {
        if let Some(mut s) = self.0.take() {
            let _ = s.logout();
        }
    }
}

// H5: connection timeouts. imap::connect does not expose a deadline, so we
// build the TCP stream manually: set SO_RCVTIMEO/SO_SNDTIMEO, do the TLS
// handshake on that stream, then create the imap Client from the TLS
// stream and read the greeting ourselves.
const IMAP_CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);
const IMAP_IO_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

fn connect(email: &str, password: &str) -> Result<ImapSession, String> {
    let tls = native_tls::TlsConnector::builder()
        .danger_accept_invalid_certs(true)
        .danger_accept_invalid_hostnames(true)
        .build()
        .map_err(|e| format!("tls builder: {e}"))?;
    let mut addrs = ("127.0.0.1", 993)
        .to_socket_addrs()
        .map_err(|e| format!("imap resolve: {e}"))?;
    let sock_addr = addrs.next().ok_or_else(|| "imap resolve: no address".to_string())?;
    let tcp = TcpStream::connect_timeout(&sock_addr, IMAP_CONNECT_TIMEOUT)
        .map_err(|e| format!("imap connect: {e}"))?;
    tcp.set_read_timeout(Some(IMAP_IO_TIMEOUT))
        .and_then(|_| tcp.set_write_timeout(Some(IMAP_IO_TIMEOUT)))
        .map_err(|e| format!("set timeout: {e}"))?;
    let tls_stream = tls
        .connect("127.0.0.1", tcp)
        .map_err(|e| format!("tls handshake: {e}"))?;
    let mut client = imap::Client::new(tls_stream);
    client
        .read_greeting()
        .map_err(|e| format!("imap greeting: {e}"))?;
    let s = client
        .login(email, password)
        .map_err(|(e, _)| format!("imap login: {e}"))?;
    Ok(s)
}

// ---------- IMAP session pool ----------
//
// One authenticated session per mailbox, reused across requests. The entry
// is keyed by email and stores only a SHA-256 of the password that logged
// in, never the password itself. Safety bounds:
// - a pooled session is re-LOGINed after POOL_MAX_AGE, so a password change
//   takes effect within that window even for the old password;
// - a request whose password hash differs must LOGIN fresh (and only
//   replaces the pooled session when that login succeeds, so a wrong
//   password cannot evict the legitimate session);
// - an idle session is NOOP-checked before reuse and reconnected on failure
//   (Dovecot drops idle connections);
// - the pool is capped; the least-recently-used idle entry is evicted.
// Operations on one mailbox serialise on the entry lock. They are short
// local round trips once the LOGIN is gone, so this is still far faster
// than parallel logins, and it keeps folder selection state coherent.
const POOL_MAX_AGE: std::time::Duration = std::time::Duration::from_secs(180);
const POOL_NOOP_AFTER: std::time::Duration = std::time::Duration::from_secs(10);
const POOL_CAP: usize = 64;

struct PooledEntry {
    pw_hash: [u8; 32],
    session: Option<SessionGuard>,
    logged_in_at: std::time::Instant,
    last_used: std::time::Instant,
}

type PoolMap = std::collections::HashMap<String, std::sync::Arc<std::sync::Mutex<PooledEntry>>>;

fn pool() -> &'static std::sync::Mutex<PoolMap> {
    static POOL: std::sync::OnceLock<std::sync::Mutex<PoolMap>> = std::sync::OnceLock::new();
    POOL.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

fn pw_hash(password: &str) -> [u8; 32] {
    let digest = ring::digest::digest(&ring::digest::SHA256, password.as_bytes());
    let mut out = [0u8; 32];
    out.copy_from_slice(digest.as_ref());
    out
}

/// A checked-out pooled session. Derefs to the IMAP session; on drop the
/// session returns to the pool (it is NOT logged out).
struct PooledSession {
    // Field order matters: `guard` must drop before `_entry` so the lock
    // is released while the Arc still keeps the entry alive.
    guard: std::mem::ManuallyDrop<std::sync::MutexGuard<'static, PooledEntry>>,
    _entry: std::sync::Arc<std::sync::Mutex<PooledEntry>>,
}

impl PooledSession {
    fn select_valid(&mut self, folder: &str) -> Result<(), String> {
        if !imap_mailbox_ok(folder) {
            return Err("imap: invalid mailbox name".to_string());
        }
        self.guard
            .session
            .as_mut()
            .expect("session present")
            .select(folder)
            .map(|_| ())
            .map_err(|e| format!("imap select: {e}"))
    }
}

impl std::ops::Deref for PooledSession {
    type Target = ImapSession;
    fn deref(&self) -> &Self::Target {
        self.guard
            .session
            .as_ref()
            .expect("session present")
    }
}

impl std::ops::DerefMut for PooledSession {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.guard
            .session
            .as_mut()
            .expect("session present")
    }
}

impl Drop for PooledSession {
    fn drop(&mut self) {
        self.guard.last_used = std::time::Instant::now();
        // SAFETY: the guard borrows the entry kept alive by `_entry`, which
        // drops after this; the transmuted 'static lifetime never escapes.
        unsafe { std::mem::ManuallyDrop::drop(&mut self.guard) }
    }
}

fn checkout(email: &str, password: &str) -> Result<PooledSession, String> {
    let hash = pw_hash(password);
    let entry = {
        let mut map = pool().lock().unwrap_or_else(|e| e.into_inner());
        if map.len() >= POOL_CAP && !map.contains_key(email) {
            // Evict the least-recently-used entry we can lock right now.
            let mut oldest: Option<(String, std::time::Instant)> = None;
            for (k, v) in map.iter() {
                if let Ok(g) = v.try_lock() {
                    if oldest.as_ref().map(|(_, t)| g.last_used < *t).unwrap_or(true) {
                        oldest = Some((k.clone(), g.last_used));
                    }
                }
            }
            if let Some((k, _)) = oldest {
                map.remove(&k);
            }
        }
        map.entry(email.to_string())
            .or_insert_with(|| {
                std::sync::Arc::new(std::sync::Mutex::new(PooledEntry {
                    pw_hash: [0u8; 32],
                    session: None,
                    logged_in_at: std::time::Instant::now(),
                    last_used: std::time::Instant::now(),
                }))
            })
            .clone()
    };
    // SAFETY: see Drop — the Arc in PooledSession keeps the entry alive for
    // exactly the guard's lifetime.
    let mut guard: std::sync::MutexGuard<'static, PooledEntry> = unsafe {
        std::mem::transmute(entry.lock().unwrap_or_else(|e| e.into_inner()))
    };
    let now = std::time::Instant::now();
    let reusable = guard.session.is_some()
        && guard.pw_hash == hash
        && now.duration_since(guard.logged_in_at) < POOL_MAX_AGE;
    if reusable {
        if now.duration_since(guard.last_used) >= POOL_NOOP_AFTER {
            let alive = guard
                .session
                .as_mut()
                .map(|s| s.noop().is_ok())
                .unwrap_or(false);
            if !alive {
                guard.session = None;
            }
        }
        if guard.session.is_some() {
            guard.last_used = now;
            return Ok(PooledSession {
                guard: std::mem::ManuallyDrop::new(guard),
                _entry: entry,
            });
        }
    }
    // Fresh LOGIN. On failure keep any existing pooled session untouched:
    // a wrong password must not evict the legitimate one.
    let session = connect(email, password)?;
    guard.session = Some(SessionGuard::new(session));
    guard.pw_hash = hash;
    guard.logged_in_at = now;
    guard.last_used = now;
    Ok(PooledSession {
        guard: std::mem::ManuallyDrop::new(guard),
        _entry: entry,
    })
}

fn role_for(name: &str) -> &'static str {
    match name.to_ascii_lowercase().as_str() {
        "inbox" => "inbox",
        "sent" | "sent items" | "sent mail" => "sent",
        "drafts" => "drafts",
        "trash" | "deleted items" | "bin" => "trash",
        "junk" | "spam" | "junk e-mail" => "junk",
        "archive" => "archive",
        _ => "other",
    }
}

// M1: IMAP mailbox names are modified UTF-7 (RFC 3501 s5.1.3). Decode so
// JMAP sees real names. Printable ASCII passes through; `&-` is a literal
// `&`; `&<base64>-` is UTF-16BE base64. RFC 3501 modified base64 uses `,`
// as the 63rd character (not `/`); `/` is unmapped and skipped.
fn decode_modified_utf7(s: &str) -> String {
    const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+,";
    let bytes = s.as_bytes();
    let mut out = String::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'&' {
            i += 1;
            if i >= bytes.len() {
                out.push('&');
                break;
            }
            if bytes[i] == b'-' {
                // "&-" -> literal "&"
                out.push('&');
                i += 1;
                continue;
            }
            // collect base64 until '-'
            let start = i;
            while i < bytes.len() && bytes[i] != b'-' {
                i += 1;
            }
            let b64 = &bytes[start..i];
            if i < bytes.len() {
                i += 1; // skip '-'
            }
            if b64.is_empty() {
                out.push('&');
                continue;
            }
            // decode base64
            let mut raw = Vec::with_capacity(b64.len() * 3 / 4);
            let mut buf: u32 = 0;
            let mut bits = 0u32;
            for &c in b64 {
                if let Some(pos) = B64.iter().position(|&x| x == c) {
                    buf = (buf << 6) | pos as u32;
                    bits += 6;
                    if bits >= 8 {
                        bits -= 8;
                        raw.push((buf >> bits) as u8);
                        buf &= (1 << bits) - 1;
                    }
                }
            }
            // UTF-16BE -> char
            let mut utf16 = Vec::with_capacity(raw.len() / 2);
            for chunk in raw.chunks(2) {
                if chunk.len() == 2 {
                    utf16.push(u16::from_be_bytes([chunk[0], chunk[1]]));
                }
            }
            match String::from_utf16(&utf16) {
                Ok(decoded) => out.push_str(&decoded),
                Err(_) => {
                    // invalid UTF-16; keep raw base64 chars
                    out.push('&');
                    out.push_str(std::str::from_utf8(b64).unwrap_or(""));
                    out.push('-');
                }
            }
        } else {
            // ASCII byte; copy as-is (input is valid UTF-8 but & breaks multibyte)
            let ch_len = utf8_len(bytes[i]);
            let end = (i + ch_len).min(bytes.len());
            out.push_str(std::str::from_utf8(&bytes[i..end]).unwrap_or(""));
            i = end;
        }
    }
    out
}

fn utf8_len(b: u8) -> usize {
    if b < 0x80 {
        1
    } else if b >> 5 == 0b110 {
        2
    } else if b >> 4 == 0b1110 {
        3
    } else if b >> 3 == 0b11110 {
        4
    } else {
        1
    }
}

fn flag_name(f: &imap::types::Flag) -> String {
    use imap::types::Flag::*;
    match f {
        Seen => "\\Seen".to_string(),
        Answered => "\\Answered".to_string(),
        Flagged => "\\Flagged".to_string(),
        Deleted => "\\Deleted".to_string(),
        Draft => "\\Draft".to_string(),
        Recent => "\\Recent".to_string(),
        MayCreate => "\\MayCreate".to_string(),
        Custom(c) => c.to_string(),
        _ => format!("{f:?}"),
    }
}

// M2: decode RFC 2047 encoded-words (=?CHARSET?ENCODING?text?=) in a header
// value. Supports B (base64) and Q (quoted-printable-ish) encodings. Falls
// back to the raw text when no encoded-word is present or decoding fails.
fn decode_rfc2047(s: &str) -> String {
    let mut out = String::new();
    let bytes = s.as_bytes();
    let mut i = 0;
    let mut any = false;
    while i < bytes.len() {
        if bytes[i] == b'=' && i + 1 < bytes.len() && bytes[i + 1] == b'?' {
            // find closing "?="
            if let Some(end) = find_encoded_word_end(bytes, i + 2) {
                let token = &s[i + 2..end];
                let parts: Vec<&str> = token.split('?').collect();
                if parts.len() == 3 {
                    let charset = parts[0].trim().to_ascii_lowercase();
                    let encoding = parts[1].to_ascii_uppercase();
                    let text = parts[2];
                    if let Some(decoded) = decode_encoded_word(&charset, &encoding, text) {
                        out.push_str(&decoded);
                        any = true;
                        i = end + 2; // skip "?="
                        continue;
                    }
                }
            }
        }
        let ch_len = utf8_len(bytes[i]);
        let end = (i + ch_len).min(bytes.len());
        out.push_str(std::str::from_utf8(&bytes[i..end]).unwrap_or(""));
        i = end;
    }
    if any {
        out
    } else {
        s.to_string()
    }
}

fn find_encoded_word_end(bytes: &[u8], from: usize) -> Option<usize> {
    let mut i = from;
    while i + 1 < bytes.len() {
        if bytes[i] == b'?' && bytes[i + 1] == b'=' {
            return Some(i);
        }
        i += 1;
    }
    None
}

fn decode_encoded_word(charset: &str, encoding: &str, text: &str) -> Option<String> {
    let raw = match encoding {
        "B" | "b" => base64_decode(text),
        "Q" | "q" => q_decode(text),
        _ => return None,
    }?;
    // Only handle UTF-8 / ASCII charsets; otherwise keep raw bytes as lossy
    let decoded = if charset == "utf-8" || charset == "utf8" || charset == "us-ascii" {
        String::from_utf8_lossy(&raw).into_owned()
    } else {
        // Best-effort: try UTF-8, else lossy
        String::from_utf8_lossy(&raw).into_owned()
    };
    Some(decoded)
}

fn base64_decode(s: &str) -> Option<Vec<u8>> {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::new();
    let mut buf: u32 = 0;
    let mut bits = 0u32;
    for c in s.bytes() {
        if c == b'=' || c == b'\r' || c == b'\n' {
            continue;
        }
        let pos = T.iter().position(|&x| x == c)? as u32;
        buf = (buf << 6) | pos;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
            buf &= (1 << bits) - 1;
        }
    }
    Some(out)
}

fn q_decode(s: &str) -> Option<Vec<u8>> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'_' => {
                out.push(b' ');
                i += 1;
            }
            b'=' if i + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok()?;
                out.push(u8::from_str_radix(hex, 16).ok()?);
                i += 3;
            }
            b'=' if i + 1 < bytes.len() && (bytes[i + 1] == b'\r' || bytes[i + 1] == b'\n') => {
                // soft line break
                i += 1;
                if i < bytes.len() && (bytes[i] == b'\r' || bytes[i] == b'\n') {
                    i += 1;
                }
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    Some(out)
}

fn header_field(headers: &[u8], field: &str) -> String {
    // M2: preserve 8-bit bytes via from_utf8_lossy only as a last resort;
    // decode RFC 2047 encoded-words so subjects/addresses are readable.
    let text = String::from_utf8_lossy(headers);
    let prefix = format!("{}:", field.to_ascii_lowercase());
    let mut out: Option<String> = None;
    for line in text.lines() {
        if (line.starts_with(' ') || line.starts_with('\t')) && out.is_some() {
            let cur = out.as_mut().unwrap();
            cur.push(' ');
            cur.push_str(line.trim());
            continue;
        }
        if out.is_some() {
            break;
        }
        if line.to_ascii_lowercase().starts_with(&prefix) {
            out = Some(line[field.len() + 1..].trim().to_string());
        }
    }
    // M2: decode RFC 2047 on the extracted value
    match out {
        Some(v) => decode_rfc2047(&v),
        None => String::new(),
    }
}

// ---------- blocking implementations ----------

fn list_folders_b(email: &str, password: &str) -> Result<Vec<FolderEntry>, String> {
    let mut s = checkout(email, password)?;
    let names = s
        .list(Some(""), Some("*"))
        .map_err(|e| format!("imap list: {e}"))?;
    Ok(folder_entries(&names))
}

// Standard role folders every mailbox should have. Names match `role_for`
// (Drafts/Sent/Junk/Trash) so the webmail can resolve role ids on a fresh
// account instead of failing with "Mailbox with role drafts not found".
// Each entry is (folder to create, role it satisfies): a mailbox that already
// has a folder for the role under another name (Spam for junk, Sent Items
// for sent, Deleted Items for trash) must not get a duplicate empty folder.
const STANDARD_FOLDERS: [(&str, &str); 4] = [
    ("Drafts", "drafts"),
    ("Sent", "sent"),
    ("Junk", "junk"),
    ("Trash", "trash"),
];

/// Standard folders missing from `existing`, by role (not just exact name).
fn missing_standard_folders(existing: &[FolderEntry]) -> Vec<&'static str> {
    STANDARD_FOLDERS
        .iter()
        .filter(|(name, role)| {
            !existing
                .iter()
                .any(|f| f.role == *role || f.name.eq_ignore_ascii_case(name))
        })
        .map(|(name, _)| *name)
        .collect()
}

fn folder_entries(
    names: &imap::types::ZeroCopy<Vec<imap::types::Name>>,
) -> Vec<FolderEntry> {
    names
        .iter()
        .map(|n| {
            // M1: decode modified UTF-7 mailbox name
            let name = decode_modified_utf7(n.name());
            FolderEntry {
                role: role_for(&name).to_string(),
                name,
            }
        })
        .collect()
}

fn ensure_standard_folders_b(email: &str, password: &str) -> Result<Vec<FolderEntry>, String> {
    let mut s = checkout(email, password)?;
    let existing = {
        let names = s
            .list(Some(""), Some("*"))
            .map_err(|e| format!("imap list: {e}"))?;
        folder_entries(&names)
    };
    for folder in missing_standard_folders(&existing) {
        // Best-effort: a concurrent create (or a server that refuses) is
        // harmless; the re-list below reports the truth.
        let _ = s.create(folder);
    }
    let names = s
        .list(Some(""), Some("*"))
        .map_err(|e| format!("imap list: {e}"))?;
    Ok(folder_entries(&names))
}

fn list_messages_b(
    email: &str,
    password: &str,
    folder: &str,
    limit: usize,
    offset: usize,
) -> Result<Vec<MessageSummary>, String> {
    let mut s = checkout(email, password)?;
    s.select_valid(folder)?;
    let mut uids: Vec<u32> = s
        .uid_search("ALL")
        .map_err(|e| format!("imap search: {e}"))?
        .into_iter()
        .collect();
    uids.sort_unstable_by(|a, b| b.cmp(a));
    let page: Vec<u32> = uids.into_iter().skip(offset).take(limit).collect();
    if page.is_empty() {
        return Ok(Vec::new());
    }
    let set = page
        .iter()
        .map(|u| u.to_string())
        .collect::<Vec<_>>()
        .join(",");
    let fetches = s
        .uid_fetch(
            &set,
            "(UID FLAGS RFC822.SIZE BODY.PEEK[HEADER.FIELDS (FROM TO SUBJECT DATE X-Spam-Score)])",
        )
        .map_err(|e| format!("imap fetch: {e}"))?;
    let mut out = Vec::new();
    for f in fetches.iter() {
        let headers = f.header().unwrap_or(&[]);
        let spam_raw = header_field(headers, "X-Spam-Score");
        let spam_score = if spam_raw.is_empty() { None } else { Some(spam_raw) };
        out.push(MessageSummary {
            uid: f.uid.unwrap_or(0),
            flags: f.flags().iter().map(flag_name).collect(),
            from: header_field(headers, "From"),
            to: header_field(headers, "To"),
            subject: header_field(headers, "Subject"),
            date: header_field(headers, "Date"),
            size: f.size.unwrap_or(0),
            spam_score,
        });
    }
    out.sort_by(|a, b| b.uid.cmp(&a.uid));
    Ok(out)
}

fn fetch_message_b(
    email: &str,
    password: &str,
    folder: &str,
    uid: u32,
) -> Result<Vec<u8>, String> {
    let mut s = checkout(email, password)?;
    s.select_valid(folder)?;
    let fetches = s
        .uid_fetch(uid.to_string(), "(UID BODY.PEEK[])")
        .map_err(|e| format!("imap fetch: {e}"))?;
    let body = fetches
        .first()
        .and_then(|f| f.body())
        .ok_or_else(|| "message not found".to_string())?
        .to_vec();
    Ok(body)
}

/// One IMAP SEARCH field: the IMAP key and its operand (already unescaped).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchField {
    pub key: String,
    pub value: String,
}

/// Build the IMAP SEARCH criteria string from structured fields.
/// Empty fields are ignored; an empty set means ALL. CHARSET UTF-8 is
/// declared whenever any operand is non-ASCII (RFC 3501 s6.4.4), which the
/// SEARCH command requires for 8-bit data.
fn build_search_criteria(fields: &[SearchField], keyword: Option<&str>) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut non_ascii = false;
    for f in fields {
        if f.value.trim().is_empty() {
            continue;
        }
        if !f.value.is_ascii() {
            non_ascii = true;
        }
        // Date operands (SINCE/BEFORE) are IMAP dates, never quoted strings.
        if f.key == "SINCE" || f.key == "BEFORE" || f.key == "ON" {
            let safe: String = f
                .value
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
                .collect();
            if !safe.is_empty() {
                parts.push(format!("{} {}", f.key, safe));
            }
            continue;
        }
        let clean = f.value.replace(['\r', '\n', '\0'], " ");
        let esc = clean.replace('\\', "\\\\").replace('"', "\\\"");
        parts.push(format!("{} \"{}\"", f.key, esc));
    }
    if let Some(kw) = keyword {
        if !kw.trim().is_empty() {
            // Well-known JMAP keywords map onto IMAP system flags; anything
            // else is a custom IMAP keyword atom.
            let flag = match kw {
                "$flagged" => Some("FLAGGED".to_string()),
                "$seen" => Some("SEEN".to_string()),
                "$answered" => Some("ANSWERED".to_string()),
                "$draft" => Some("DRAFT".to_string()),
                "$deleted" => Some("DELETED".to_string()),
                _ => None,
            };
            if let Some(flag) = flag {
                parts.push(flag);
            } else {
                let atom: String = kw
                    .chars()
                    .filter(|c| c.is_ascii_alphanumeric() || *c == '$' || *c == '_' || *c == '-')
                    .collect();
                if !atom.is_empty() {
                    parts.push(format!("KEYWORD {atom}"));
                }
            }
        }
    }
    let base = if parts.is_empty() {
        "ALL".to_string()
    } else {
        parts.join(" ")
    };
    if non_ascii {
        format!("CHARSET UTF-8 {base}")
    } else {
        base
    }
}

fn search_fields_b(
    email: &str,
    password: &str,
    folder: &str,
    fields: &[SearchField],
    keyword: Option<&str>,
) -> Result<Vec<u32>, String> {
    let mut s = checkout(email, password)?;
    s.select_valid(folder)?;
    let criteria = build_search_criteria(fields, keyword);
    let mut uids: Vec<u32> = s
        .uid_search(&criteria)
        .map_err(|e| format!("imap search: {e}"))?
        .into_iter()
        .collect();
    uids.sort_unstable_by(|a, b| b.cmp(a));
    Ok(uids)
}

/// Search several folders over ONE IMAP session. A Dovecot login costs
/// ~0.3-0.4s here, so the old one-login-per-folder fan-out made a global
/// webmail search take ~3.9s even on a near-empty mailbox (auth login +
/// folder list + one login per folder + one login per fetched message).
/// `folders: None` lists every folder on the same session first.
/// A folder that cannot be selected/searched contributes no hits instead
/// of failing the whole search (same tolerance as the old fan-out).
fn search_fields_multi_b(
    email: &str,
    password: &str,
    folders: Option<Vec<String>>,
    fields: &[SearchField],
    keyword: Option<&str>,
) -> Result<Vec<(String, Vec<u32>)>, String> {
    let mut s = checkout(email, password)?;
    let folders = match folders {
        Some(f) => f,
        None => {
            let names = s
                .list(Some(""), Some("*"))
                .map_err(|e| format!("imap list: {e}"))?;
            folder_entries(&names).into_iter().map(|f| f.name).collect()
        }
    };
    let criteria = build_search_criteria(fields, keyword);
    let mut out = Vec::with_capacity(folders.len());
    for folder in folders {
        let uids = if s.select_valid(&folder).is_ok() {
            let mut uids: Vec<u32> = s
                .uid_search(&criteria)
                .map(|set| set.into_iter().collect())
                .unwrap_or_default();
            uids.sort_unstable_by(|a, b| b.cmp(a));
            uids
        } else {
            Vec::new()
        };
        out.push((folder, uids));
    }
    Ok(out)
}

/// True when a message with this Message-ID already exists in any folder,
/// checked over one IMAP session (import dedup).
fn message_id_exists_b(email: &str, password: &str, message_id: &str) -> Result<bool, String> {
    let mut s = checkout(email, password)?;
    let names = s
        .list(Some(""), Some("*"))
        .map_err(|e| format!("imap list: {e}"))?;
    for entry in folder_entries(&names) {
        if s.select_valid(&entry.name).is_ok()
            && find_uid_by_message_id(&mut s, message_id).is_some()
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// One fetched message: raw bytes (full, or the first LIST_FETCH_BYTES in
/// list mode), flags, and the true RFC822 size so callers can tell whether
/// list-mode bytes were truncated.
pub struct FetchedMessage {
    pub raw: Vec<u8>,
    pub flags: Vec<String>,
    pub size: u32,
}

/// List-mode partial fetch cap. Headers + preview + attachment metadata of
/// ordinary mail fit easily; a multi-MB attachment no longer crosses IMAP
/// just to render a list row.
pub const LIST_FETCH_BYTES: u32 = 32768;

/// Fetch raw message + flags for many ids over ONE pooled session, grouped
/// by folder with a single UID FETCH per folder. Result order matches
/// `ids`; a missing/unfetchable message yields None at its position.
/// `full=false` is Email/get list mode: partial fetch, no body transfer
/// for large messages.
fn fetch_messages_b(
    email: &str,
    password: &str,
    ids: &[(String, u32)],
    full: bool,
) -> Result<Vec<Option<FetchedMessage>>, String> {
    let mut out: Vec<Option<FetchedMessage>> = ids.iter().map(|_| None).collect();
    if ids.is_empty() {
        return Ok(out);
    }
    let mut s = checkout(email, password)?;
    // Group positions by folder, keeping first-seen folder order.
    let mut folders: Vec<String> = Vec::new();
    for (folder, _) in ids {
        if !folders.contains(folder) {
            folders.push(folder.clone());
        }
    }
    for folder in folders {
        if s.select_valid(&folder).is_err() {
            continue;
        }
        let positions: Vec<usize> = ids
            .iter()
            .enumerate()
            .filter(|(_, (f, _))| *f == folder)
            .map(|(i, _)| i)
            .collect();
        let set = positions
            .iter()
            .map(|&i| ids[i].1.to_string())
            .collect::<Vec<_>>()
            .join(",");
        let query = if full {
            "(UID FLAGS RFC822.SIZE BODY.PEEK[])".to_string()
        } else {
            format!("(UID FLAGS RFC822.SIZE BODY.PEEK[]<0.{LIST_FETCH_BYTES}>)")
        };
        let fetches = match s.uid_fetch(&set, &query) {
            Ok(f) => f,
            Err(_) => continue,
        };
        for fetch in fetches.iter() {
            let (Some(uid), Some(body)) = (fetch.uid, fetch.body()) else {
                continue;
            };
            let flags: Vec<String> = fetch.flags().iter().map(flag_name).collect();
            let size = fetch.size.unwrap_or(body.len() as u32);
            for &i in &positions {
                if ids[i].1 == uid {
                    out[i] = Some(FetchedMessage {
                        raw: body.to_vec(),
                        flags: flags.clone(),
                        size,
                    });
                }
            }
        }
    }
    Ok(out)
}



/// Parse `* STATUS "INBOX" (MESSAGES 30 UNSEEN 30)` into (total, unseen).
fn parse_status_counts(text: &str) -> Option<(u64, u64)> {
    let grab = |key: &str| -> Option<u64> {
        let at = text.find(key)? + key.len();
        text[at..]
            .trim_start()
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect::<String>()
            .parse()
            .ok()
    };
    Some((grab("MESSAGES")?, grab("UNSEEN")?))
}

/// (total, unseen) for one folder via STATUS — no SELECT, no SEARCH scans.
/// Falls back to SELECT + SEARCH when STATUS is refused (e.g. some servers
/// reject STATUS on the currently selected mailbox).
fn folder_counts_on(s: &mut PooledSession, folder: &str) -> (u64, u64) {
    if imap_mailbox_ok(folder) {
        // Raw STATUS + own parse: the imap crate routes STATUS replies to
        // its unsolicited channel and leaves Mailbox.exists at 0.
        let quoted = folder.replace('\\', "\\\\").replace('"', "\\\"");
        if let Ok(raw) =
            s.run_command_and_read_response(format!("STATUS \"{quoted}\" (MESSAGES UNSEEN)"))
        {
            if let Some(counts) = parse_status_counts(&String::from_utf8_lossy(&raw)) {
                return counts;
            }
        }
    }
    if s.select_valid(folder).is_ok() {
        let total = s.uid_search("ALL").map(|set| set.len() as u64).unwrap_or(0);
        let unseen = s
            .uid_search("UNSEEN")
            .map(|set| set.len() as u64)
            .unwrap_or(0);
        (total, unseen)
    } else {
        (0, 0)
    }
}

/// (total, unseen) for many folders over ONE IMAP session (Mailbox/get).
fn folder_counts_multi_b(
    email: &str,
    password: &str,
    folders: &[String],
) -> Result<Vec<(u64, u64)>, String> {
    let mut s = checkout(email, password)?;
    Ok(folders.iter().map(|f| folder_counts_on(&mut s, f)).collect())
}


/// Mailbox/get in ONE checkout: list folders, create missing standard
/// folders, then STATUS counts for each. The old path paid three LOGINs
/// (auth verify, ensure, counts) plus two SEARCHes per folder.
fn mailbox_list_with_counts_b(
    email: &str,
    password: &str,
) -> Result<Vec<(FolderEntry, u64, u64)>, String> {
    let mut s = checkout(email, password)?;
    let list = |s: &mut PooledSession| -> Result<Vec<FolderEntry>, String> {
        let names = s
            .list(Some(""), Some("*"))
            .map_err(|e| format!("imap list: {e}"))?;
        Ok(folder_entries(&names))
    };
    let mut folders = list(&mut s)?;
    let missing = missing_standard_folders(&folders);
    if !missing.is_empty() {
        for folder in missing {
            let _ = s.create(folder);
        }
        folders = list(&mut s)?;
    }
    Ok(folders
        .into_iter()
        .map(|f| {
            let (total, unseen) = folder_counts_on(&mut s, &f.name);
            (f, total, unseen)
        })
        .collect())
}

/// Quota used bytes in ONE checkout: sum RFC822.SIZE over every folder.
/// The old path paid a LOGIN per folder (auth + list + one per folder),
/// which made Quota/get the slowest call in the first webmail load.
fn total_size_all_b(email: &str, password: &str) -> Result<u64, String> {
    let mut s = checkout(email, password)?;
    let names = s
        .list(Some(""), Some("*"))
        .map_err(|e| format!("imap list: {e}"))?;
    let folders = folder_entries(&names);
    let mut used: u64 = 0;
    for f in folders {
        if s.select_valid(&f.name).is_err() {
            continue;
        }
        let uids: Vec<u32> = match s.uid_search("ALL") {
            Ok(set) => set.into_iter().collect(),
            Err(_) => continue,
        };
        if uids.is_empty() {
            continue;
        }
        let set = uids
            .iter()
            .map(|u| u.to_string())
            .collect::<Vec<_>>()
            .join(",");
        if let Ok(fetches) = s.uid_fetch(&set, "(RFC822.SIZE)") {
            used = used.saturating_add(
                fetches.iter().filter_map(|f| f.size).map(|v| v as u64).sum::<u64>(),
            );
        }
    }
    Ok(used)
}

fn search_b(
    email: &str,
    password: &str,
    folder: &str,
    query: &str,
) -> Result<Vec<u32>, String> {
    let fields = if query.trim().is_empty() {
        Vec::new()
    } else {
        vec![SearchField {
            key: "TEXT".to_string(),
            value: query.to_string(),
        }]
    };
    search_fields_b(email, password, folder, &fields, None)
}

fn folder_counts_b(email: &str, password: &str, folder: &str) -> Result<(u64, u64), String> {
    let mut s = checkout(email, password)?;
    s.select_valid(folder)?;
    let total = s
        .uid_search("ALL")
        .map_err(|e| format!("imap search all: {e}"))?
        .len() as u64;
    let unseen = s
        .uid_search("UNSEEN")
        .map_err(|e| format!("imap search unseen: {e}"))?
        .len() as u64;
    Ok((total, unseen))
}

// M5: lightweight size sum. Fetch only RFC822.SIZE (no headers/bodies) so a
// large folder does not transfer megabytes of header data, and no artificial
// 100k cap undercounts big mailboxes.
fn folder_total_size_b(email: &str, password: &str, folder: &str) -> Result<u64, String> {
    let mut s = checkout(email, password)?;
    s.select_valid(folder)?;
    let uids: Vec<u32> = s
        .uid_search("ALL")
        .map_err(|e| format!("imap search all: {e}"))?
        .into_iter()
        .collect();
    if uids.is_empty() {
        return Ok(0);
    }
    let set = uids
        .iter()
        .map(|u| u.to_string())
        .collect::<Vec<_>>()
        .join(",");
    let fetches = s
        .uid_fetch(&set, "(RFC822.SIZE)")
        .map_err(|e| format!("imap fetch size: {e}"))?;
    Ok(fetches
        .iter()
        .filter_map(|f| f.size)
        .map(|s| s as u64)
        .sum())
}

fn fetch_flags_b(email: &str, password: &str, folder: &str, uid: u32) -> Result<Vec<String>, String> {
    let mut s = checkout(email, password)?;
    s.select_valid(folder)?;
    let fetches = s
        .uid_fetch(uid.to_string(), "(FLAGS)")
        .map_err(|e| format!("imap fetch: {e}"))?;
    let flags = fetches
        .first()
        .map(|f| f.flags().iter().map(flag_name).collect())
        .unwrap_or_default();
    Ok(flags)
}

// M7: after append, find the new message UID via its unique Message-ID.
// The caller builds the RFC822 with a Message-ID; we search for it.
fn find_uid_by_message_id(s: &mut ImapSession, message_id: &str) -> Option<u32> {
    // Escape " as \" and \ as \\ for IMAP quoted-string safety
    let clean = message_id.replace(['\r', '\n', '\0'], "");
    let escaped = clean.replace('\\', "\\\\").replace('"', "\\\"");
    let criteria = format!("HEADER Message-ID \"{}\"", escaped);
    match s.uid_search(&criteria) {
        Ok(uids) if !uids.is_empty() => uids.into_iter().next(),
        _ => None,
    }
}

fn extract_message_id(content: &[u8]) -> Option<String> {
    // Find "Message-ID: <...>" in the headers (before blank line)
    let headers_end = content.windows(4).position(|w| w == b"\r\n\r\n")?;
    let headers = std::str::from_utf8(&content[..headers_end]).ok()?;
    for line in headers.lines() {
        if line.to_ascii_lowercase().starts_with("message-id:") {
            let val = line["message-id:".len()..].trim();
            // Extract <...> content
            if let Some(start) = val.find('<') {
                if let Some(end) = val.find('>') {
                    return Some(val[start + 1..end].to_string());
                }
            }
        }
    }
    None
}

fn append_b(email: &str, password: &str, folder: &str, content: &[u8]) -> Result<u32, String> {
    append_full_b(email, password, folder, content, &[], None)
}

/// Append preserving flags and internal date (mail import). `flags` are IMAP
/// flag atoms (`\Seen`, `\Flagged`, custom keywords); `date_rfc3339` is the
/// original received date when known.
fn append_full_b(
    email: &str,
    password: &str,
    folder: &str,
    content: &[u8],
    flags: &[String],
    date_rfc3339: Option<&str>,
) -> Result<u32, String> {
    if !imap_mailbox_ok(folder) {
        return Err("imap: invalid mailbox name".to_string());
    }
    let message_id = extract_message_id(content);
    let mut s = checkout(email, password)?;
    match append_and_find_uid(&mut s, folder, content, message_id.as_deref(), flags, date_rfc3339) {
        Ok(uid) => Ok(uid),
        Err(e) => {
            // Dovecot answers APPEND to a missing mailbox with
            // `NO [TRYCREATE] Mailbox doesn't exist` INSTEAD of the `+`
            // continuation, so the IMAP crate returns a generic `Append`
            // error before the server text is read. Decide by probing
            // with CREATE: retry the append only if CREATE succeeded
            // (folder genuinely missing). If CREATE fails (folder
            // already existed), return the ORIGINAL append error
            // unchanged so quota/size-limit failures still surface
            // immediately.
            if s.create(folder).is_err() {
                return Err(e);
            }
            append_and_find_uid(&mut s, folder, content, message_id.as_deref(), flags, date_rfc3339)
        }
    }
}

fn imap_flag(flag: &str) -> Option<imap::types::Flag<'static>> {
    use imap::types::Flag::*;
    Some(match flag {
        "\\Seen" => Seen,
        "\\Answered" => Answered,
        "\\Flagged" => Flagged,
        "\\Deleted" => Deleted,
        "\\Draft" => Draft,
        other if imap_flag_ok(other) && !other.starts_with('\\') => {
            Custom(std::borrow::Cow::Owned(other.to_string()))
        }
        _ => return None,
    })
}

// M6+M7: append `content` to `folder`, then find the new message UID via its
// unique Message-ID. Returns 0 when the Message-ID search misses.
fn append_and_find_uid(
    s: &mut ImapSession,
    folder: &str,
    content: &[u8],
    message_id: Option<&str>,
    flags: &[String],
    date_rfc3339: Option<&str>,
) -> Result<u32, String> {
    if !imap_mailbox_ok(folder) {
        return Err("imap: invalid mailbox name".to_string());
    }
    let flag_list: Vec<imap::types::Flag<'static>> =
        flags.iter().filter_map(|f| imap_flag(f)).collect();
    let date = date_rfc3339.and_then(|d| chrono::DateTime::parse_from_rfc3339(d).ok());
    s.append_with_flags_and_date(folder, content, &flag_list, date)
        .map_err(|e| format!("imap append: {e}"))?;
    if let Some(mid) = message_id {
        // Best-effort UID lookup; never treat a select/search failure as an
        // append failure (that would trigger a create+retry and double-append).
        if s.select(folder).is_ok() {
            if let Some(uid) = find_uid_by_message_id(s, mid) {
                return Ok(uid);
            }
        }
    }
    Ok(0)
}

fn create_folder_b(email: &str, password: &str, folder: &str) -> Result<(), String> {
    if !imap_mailbox_ok(folder) {
        return Err("imap: invalid mailbox name".to_string());
    }
    let mut s = checkout(email, password)?;
    s.create(folder)
        .map_err(|e| format!("imap create: {e}"))?;
    Ok(())
}

/// IMAP flag atom: system flags carry a leading backslash (\\Seen, \\Flagged,
/// \\Draft); custom keywords are plain atoms. Rejecting the backslash made
/// every keyword update (star/snooze/read) fail server-side.
fn imap_flag_ok(flag: &str) -> bool {
    let atom = flag.strip_prefix('\\').unwrap_or(flag);
    !atom.is_empty()
        && atom
            .chars()
            .all(|c| matches!(c, 'A'..='Z' | 'a'..='z' | '0'..='9' | '$' | '-' | '_'))
}

fn set_flag_b(
    email: &str,
    password: &str,
    folder: &str,
    uid: u32,
    flag: &str,
    add: bool,
) -> Result<(), String> {
    if !imap_flag_ok(flag) {
        return Err("imap: invalid flag".to_string());
    }
    let mut s = checkout(email, password)?;
    s.select_valid(folder)?;
    let op = if add { "+FLAGS" } else { "-FLAGS" };
    s.uid_store(uid.to_string(), format!("{op} ({flag})"))
        .map_err(|e| format!("imap store: {e}"))?;
    Ok(())
}

fn delete_b(email: &str, password: &str, folder: &str, uid: u32) -> Result<(), String> {
    let mut s = checkout(email, password)?;
    s.select_valid(folder)?;
    s.uid_store(uid.to_string(), "+FLAGS (\\Deleted)")
        .map_err(|e| format!("imap store: {e}"))?;
    s.uid_expunge(uid.to_string())
        .map_err(|e| format!("imap expunge: {e}"))?;
    Ok(())
}

/// M7-style real move: RFC 6851 UID MOVE. Copies the message from `from_folder`
/// into `to_folder` and removes it from the source in one atomic server action,
/// then implicitly expunges the source. Returns 404-equivalent for unknown UIDs
/// (server reports NO).
fn move_message_b(
    email: &str,
    password: &str,
    from_folder: &str,
    uid: u32,
    to_folder: &str,
) -> Result<(), String> {
    if !imap_mailbox_ok(from_folder) || !imap_mailbox_ok(to_folder) {
        return Err("imap: invalid mailbox name".to_string());
    }
    let mut s = checkout(email, password)?;
    s.select_valid(from_folder)?;
    s.uid_mv(uid.to_string(), to_folder)
        .map_err(|e| format!("imap move: {e}"))?;
    Ok(())
}

// Check whether uid exists in folder without downloading the message.
fn message_exists_b(email: &str, password: &str, folder: &str, uid: u32) -> Result<bool, String> {
    let mut s = checkout(email, password)?;
    s.select_valid(folder)?;
    let fetches = s
        .uid_fetch(uid.to_string(), "(UID)")
        .map_err(|e| format!("imap fetch: {e}"))?;
    Ok(!fetches.is_empty())
}

// ---------- SMTP submission (hand-rolled, STARTTLS + AUTH PLAIN) ----------

fn b64encode(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let b = [
            chunk[0] as u32,
            *chunk.get(1).unwrap_or(&0) as u32,
            *chunk.get(2).unwrap_or(&0) as u32,
        ];
        let n = (b[0] << 16) | (b[1] << 8) | b[2];
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            T[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            T[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

struct Smtp<S: Read + Write> {
    reader: BufReader<S>,
}

impl<S: Read + Write> Smtp<S> {
    fn read_reply(&mut self) -> Result<u32, String> {
        let mut line = String::new();
        loop {
            line.clear();
            let n = self
                .reader
                .read_line(&mut line)
                .map_err(|e| format!("smtp read: {e}"))?;
            if n == 0 {
                return Err("smtp: connection closed".to_string());
            }
            let code: u32 = line
                .get(0..3)
                .and_then(|c| c.parse().ok())
                .ok_or_else(|| format!("smtp: bad reply {line:?}"))?;
            if line.chars().nth(3) != Some('-') {
                return Ok(code);
            }
        }
    }

    fn cmd(&mut self, cmd: &str, expect: u32) -> Result<(), String> {
        self.reader
            .get_mut()
            .write_all(format!("{cmd}\r\n").as_bytes())
            .map_err(|e| format!("smtp write: {e}"))?;
        let code = self.read_reply()?;
        if code != expect {
            return Err(format!("smtp: expected {expect}, got {code} for {cmd:?}"));
        }
        Ok(())
    }
}

fn envelope_addr_ok(addr: &str) -> bool {
    !addr.is_empty()
        && addr.len() <= 254
        && addr.chars().all(|c| matches!(c, 'a'..='z' | 'A'..='Z' | '0'..='9' | '.' | '@' | '_' | '-' | '+'))
}

fn send_b(
    email: &str,
    password: &str,
    from: &str,
    to: &[String],
    rfc822: &[u8],
) -> Result<(), String> {
    if !envelope_addr_ok(from) {
        return Err("smtp: invalid mailFrom address".to_string());
    }
    for rcpt in to {
        if !envelope_addr_ok(rcpt) {
            return Err("smtp: invalid rcptTo address".to_string());
        }
    }
    let tcp = TcpStream::connect(("127.0.0.1", 587)).map_err(|e| format!("smtp connect: {e}"))?;
    let mut s = Smtp {
        reader: BufReader::new(tcp),
    };
    if s.read_reply()? != 220 {
        return Err("smtp: no greeting".to_string());
    }
    s.cmd("EHLO affinmail.local", 250)?;
    s.cmd("STARTTLS", 220)?;
    let tcp = s.reader.into_inner();
    let tls = native_tls::TlsConnector::builder()
        .danger_accept_invalid_certs(true)
        .danger_accept_invalid_hostnames(true)
        .build()
        .map_err(|e| format!("tls builder: {e}"))?;
    let tls_stream = tls
        .connect("127.0.0.1", tcp)
        .map_err(|e| format!("smtp tls: {e}"))?;
    let mut s = Smtp {
        reader: BufReader::new(tls_stream),
    };
    s.cmd("EHLO affinmail.local", 250)?;
    let auth = b64encode(format!("\0{email}\0{password}").as_bytes());
    s.cmd(&format!("AUTH PLAIN {auth}"), 235)?;
    s.cmd(&format!("MAIL FROM:<{from}>"), 250)?;
    for rcpt in to {
        s.cmd(&format!("RCPT TO:<{rcpt}>"), 250)?;
    }
    s.cmd("DATA", 354)?;
    // dot-stuff lines beginning with '.'
    let text = String::from_utf8_lossy(rfc822);
    let mut stuffed = String::new();
    for line in text.lines() {
        if line.starts_with('.') {
            stuffed.push('.');
        }
        stuffed.push_str(line);
        stuffed.push_str("\r\n");
    }
    stuffed.push_str(".\r\n");
    s.reader
        .get_mut()
        .write_all(stuffed.as_bytes())
        .map_err(|e| format!("smtp write data: {e}"))?;
    if s.read_reply()? != 250 {
        return Err("smtp: message not accepted".to_string());
    }
    let _ = s.cmd("QUIT", 221);
    Ok(())
}

// ---------- async wrappers ----------

pub async fn list_folders(email: String, password: String) -> Result<Vec<FolderEntry>, String> {
    task::spawn_blocking(move || list_folders_b(&email, &password))
        .await
        .map_err(|e| format!("join: {e}"))?
}

pub async fn list_messages(
    email: String,
    password: String,
    folder: String,
    limit: usize,
    offset: usize,
) -> Result<Vec<MessageSummary>, String> {
    task::spawn_blocking(move || list_messages_b(&email, &password, &folder, limit, offset))
        .await
        .map_err(|e| format!("join: {e}"))?
}

pub async fn fetch_message(
    email: String,
    password: String,
    folder: String,
    uid: u32,
) -> Result<Vec<u8>, String> {
    task::spawn_blocking(move || fetch_message_b(&email, &password, &folder, uid))
        .await
        .map_err(|e| format!("join: {e}"))?
}

pub async fn search_basic(
    email: String,
    password: String,
    folder: String,
    query: String,
) -> Result<Vec<u32>, String> {
    task::spawn_blocking(move || search_b(&email, &password, &folder, &query))
        .await
        .map_err(|e| format!("join: {e}"))?
}

pub async fn folder_counts(
    email: String,
    password: String,
    folder: String,
) -> Result<(u64, u64), String> {
    task::spawn_blocking(move || folder_counts_b(&email, &password, &folder))
        .await
        .map_err(|e| format!("join: {e}"))?
}

pub async fn folder_total_size(
    email: String,
    password: String,
    folder: String,
) -> Result<u64, String> {
    task::spawn_blocking(move || folder_total_size_b(&email, &password, &folder))
        .await
        .map_err(|e| format!("join: {e}"))?
}

pub async fn fetch_flags(
    email: String,
    password: String,
    folder: String,
    uid: u32,
) -> Result<Vec<String>, String> {
    task::spawn_blocking(move || fetch_flags_b(&email, &password, &folder, uid))
        .await
        .map_err(|e| format!("join: {e}"))?
}

pub async fn append_message(
    email: String,
    password: String,
    folder: String,
    content: Vec<u8>,
) -> Result<u32, String> {
    task::spawn_blocking(move || append_b(&email, &password, &folder, &content))
        .await
        .map_err(|e| format!("join: {e}"))?
}

/// Append preserving flags/internal date (mail import).
pub async fn append_message_full(
    email: String,
    password: String,
    folder: String,
    content: Vec<u8>,
    flags: Vec<String>,
    date_rfc3339: Option<String>,
) -> Result<u32, String> {
    task::spawn_blocking(move || {
        append_full_b(
            &email,
            &password,
            &folder,
            &content,
            &flags,
            date_rfc3339.as_deref(),
        )
    })
    .await
    .map_err(|e| format!("join: {e}"))?
}

/// Search many folders (or all when `folders` is None) on one IMAP session.
pub async fn search_fields_multi(
    email: String,
    password: String,
    folders: Option<Vec<String>>,
    fields: Vec<SearchField>,
    keyword: Option<String>,
) -> Result<Vec<(String, Vec<u32>)>, String> {
    task::spawn_blocking(move || {
        search_fields_multi_b(&email, &password, folders, &fields, keyword.as_deref())
    })
    .await
    .map_err(|e| format!("join: {e}"))?
}

/// Fetch many messages (raw + flags) on one pooled session, order
/// preserved. `full=false` partial-fetches for Email/get list mode.
pub async fn fetch_messages(
    email: String,
    password: String,
    ids: Vec<(String, u32)>,
    full: bool,
) -> Result<Vec<Option<FetchedMessage>>, String> {
    task::spawn_blocking(move || fetch_messages_b(&email, &password, &ids, full))
        .await
        .map_err(|e| format!("join: {e}"))?
}

/// (total, unseen) for many folders on one IMAP session.
pub async fn folder_counts_multi(
    email: String,
    password: String,
    folders: Vec<String>,
) -> Result<Vec<(u64, u64)>, String> {
    task::spawn_blocking(move || folder_counts_multi_b(&email, &password, &folders))
        .await
        .map_err(|e| format!("join: {e}"))?
}


/// Mailbox/get data (folders + counts) in one pooled checkout.
pub async fn mailbox_list_with_counts(
    email: String,
    password: String,
) -> Result<Vec<(FolderEntry, u64, u64)>, String> {
    task::spawn_blocking(move || mailbox_list_with_counts_b(&email, &password))
        .await
        .map_err(|e| format!("join: {e}"))?
}

/// Total mailbox size across all folders in one pooled checkout (Quota/get).
pub async fn total_size_all(email: String, password: String) -> Result<u64, String> {
    task::spawn_blocking(move || total_size_all_b(&email, &password))
        .await
        .map_err(|e| format!("join: {e}"))?
}

/// Import dedup: does this Message-ID already exist anywhere in the account?
pub async fn message_id_exists(
    email: String,
    password: String,
    message_id: String,
) -> Result<bool, String> {
    task::spawn_blocking(move || message_id_exists_b(&email, &password, &message_id))
        .await
        .map_err(|e| format!("join: {e}"))?
}

pub async fn create_folder(
    email: String,
    password: String,
    folder: String,
) -> Result<(), String> {
    task::spawn_blocking(move || create_folder_b(&email, &password, &folder))
        .await
        .map_err(|e| format!("join: {e}"))?
}

fn rename_folder_b(
    email: &str,
    password: &str,
    from: &str,
    to: &str,
) -> Result<(), String> {
    if !imap_mailbox_ok(from) || !imap_mailbox_ok(to) {
        return Err("imap: invalid mailbox name".to_string());
    }
    let mut s = checkout(email, password)?;
    s.rename(from, to).map_err(|e| format!("imap rename: {e}"))?;
    Ok(())
}

fn delete_folder_b(email: &str, password: &str, folder: &str) -> Result<(), String> {
    if !imap_mailbox_ok(folder) {
        return Err("imap: invalid mailbox name".to_string());
    }
    let mut s = checkout(email, password)?;
    s.delete(folder).map_err(|e| format!("imap delete: {e}"))?;
    Ok(())
}

pub async fn rename_folder(
    email: String,
    password: String,
    from: String,
    to: String,
) -> Result<(), String> {
    task::spawn_blocking(move || rename_folder_b(&email, &password, &from, &to))
        .await
        .map_err(|e| format!("join: {e}"))?
}

/// List folders, creating the standard role folders that are missing. Used by
/// Mailbox/get so Drafts/Sent always resolve on a fresh mailbox.
pub async fn ensure_standard_folders(
    email: String,
    password: String,
) -> Result<Vec<FolderEntry>, String> {
    task::spawn_blocking(move || ensure_standard_folders_b(&email, &password))
        .await
        .map_err(|e| format!("join: {e}"))?
}

pub async fn delete_folder(
    email: String,
    password: String,
    folder: String,
) -> Result<(), String> {
    task::spawn_blocking(move || delete_folder_b(&email, &password, &folder))
        .await
        .map_err(|e| format!("join: {e}"))?
}

pub async fn search_fields(
    email: String,
    password: String,
    folder: String,
    fields: Vec<SearchField>,
    keyword: Option<String>,
) -> Result<Vec<u32>, String> {
    task::spawn_blocking(move || {
        search_fields_b(&email, &password, &folder, &fields, keyword.as_deref())
    })
    .await
    .map_err(|e| format!("join: {e}"))?
}

pub async fn set_flag(
    email: String,
    password: String,
    folder: String,
    uid: u32,
    flag: String,
    add: bool,
) -> Result<(), String> {
    task::spawn_blocking(move || set_flag_b(&email, &password, &folder, uid, &flag, add))
        .await
        .map_err(|e| format!("join: {e}"))?
}

pub async fn delete_message(
    email: String,
    password: String,
    folder: String,
    uid: u32,
) -> Result<(), String> {
    task::spawn_blocking(move || delete_b(&email, &password, &folder, uid))
        .await
        .map_err(|e| format!("join: {e}"))?
}

pub async fn move_message(
    email: String,
    password: String,
    folder: String,
    uid: u32,
    to_folder: String,
) -> Result<(), String> {
    task::spawn_blocking(move || move_message_b(&email, &password, &folder, uid, &to_folder))
        .await
        .map_err(|e| format!("join: {e}"))?
}

pub async fn message_exists(
    email: String,
    password: String,
    folder: String,
    uid: u32,
) -> Result<bool, String> {
    task::spawn_blocking(move || message_exists_b(&email, &password, &folder, uid))
        .await
        .map_err(|e| format!("join: {e}"))?
}

pub async fn send_message(
    email: String,
    password: String,
    from: String,
    to: Vec<String>,
    rfc822: Vec<u8>,
) -> Result<(), String> {
    // F-052: hold outbound mail for a suspended domain. This is the single
    // choke point every outbound send routes through (the JMAP
    // EmailSubmission/set path), so the gate lives here. The DB is the source
    // of truth. On a check failure we fail closed — the message is not sent;
    // the caller keeps the draft, giving a clear retry path.
    if crate::provision_db::database_configured() {
        let sender = if from.trim().is_empty() { &email } else { &from };
        if let Some(domain) = crate::stats::addr_domain(sender) {
            let client = crate::provision_db::connect_db()
                .await
                .map_err(|e| format!("suspension check: db connect failed: {e}"))?;
            if let Some(reason) = crate::provision_db::is_domain_suspended(&client, &domain)
                .await
                .map_err(|e| format!("suspension check failed: {e}"))?
            {
                return Err(format!(
                    "domain suspended: outbound mail for {domain} is held ({reason})"
                ));
            }
        }
    }
    task::spawn_blocking(move || send_b(&email, &password, &from, &to, &rfc822))
        .await
        .map_err(|e| format!("join: {e}"))?
}

#[cfg(test)]
mod search_tests {
    use super::*;

    fn f(key: &str, value: &str) -> SearchField {
        SearchField { key: key.to_string(), value: value.to_string() }
    }


    #[test]
    fn parses_status_counts() {
        assert_eq!(
            parse_status_counts("* STATUS \"INBOX\" (MESSAGES 30 UNSEEN 7)\r\n"),
            Some((30, 7))
        );
        assert_eq!(parse_status_counts("* OK done"), None);
    }

    #[test]
    fn empty_fields_search_all() {
        assert_eq!(build_search_criteria(&[], None), "ALL");
        assert_eq!(build_search_criteria(&[f("FROM", "  ")], None), "ALL");
    }

    #[test]
    fn builds_multi_field_criteria() {
        let crit = build_search_criteria(&[f("FROM", "alice"), f("SUBJECT", "invoice")], None);
        assert_eq!(crit, "FROM \"alice\" SUBJECT \"invoice\"");
    }

    #[test]
    fn declares_charset_for_non_ascii() {
        let crit = build_search_criteria(&[f("SUBJECT", "বিল")], None);
        assert!(crit.starts_with("CHARSET UTF-8 "));
        assert!(crit.contains("SUBJECT \"বিল\""));
    }

    #[test]
    fn escapes_quotes_and_backslashes() {
        let crit = build_search_criteria(&[f("TEXT", "a\"b\\c")], None);
        assert_eq!(crit, "TEXT \"a\\\"b\\\\c\"");
    }

    #[test]
    fn strips_control_characters_from_field_values() {
        let crit = build_search_criteria(&[f("FROM", "a\r\nB UID 1\0")], None);
        assert_eq!(crit, "FROM \"a  B UID 1 \"");
    }

    #[test]
    fn date_operands_are_unquoted_imap_dates() {
        let crit = build_search_criteria(&[f("SINCE", "04-Dec-2026")], None);
        assert_eq!(crit, "SINCE 04-Dec-2026");
        // Anything outside the date alphabet is stripped, not quoted.
        let crit = build_search_criteria(&[f("BEFORE", "04-Dec-2026\" UID 1")], None);
        assert_eq!(crit, "BEFORE 04-Dec-2026UID1");
    }

    #[test]
    fn appends_keyword_atom() {
        // Well-known JMAP keywords map to IMAP system flags.
        assert_eq!(build_search_criteria(&[], Some("$flagged")), "FLAGGED");
        assert_eq!(build_search_criteria(&[], Some("$seen")), "SEEN");
        // Custom keywords stay as KEYWORD atoms with unsafe chars stripped.
        let crit = build_search_criteria(&[], Some("$snoozed"));
        assert_eq!(crit, "KEYWORD $snoozed");
        let crit = build_search_criteria(&[], Some("bad) UID 1"));
        assert_eq!(crit, "KEYWORD badUID1");
    }
    #[test]
    fn system_flags_with_backslash_are_valid() {
        for flag in [r"\Seen", r"\Flagged", r"\Draft", r"\Answered", r"\Deleted"] {
            assert!(imap_flag_ok(flag), "{flag}");
        }
        assert!(imap_flag_ok("$snoozed"));
        assert!(!imap_flag_ok(""));
        assert!(!imap_flag_ok(r"\"));
        assert!(!imap_flag_ok(r"Seen) (\Deleted"));
    }
}

#[cfg(test)]
mod standard_folder_tests {
    use super::*;

    fn entry(name: &str) -> FolderEntry {
        FolderEntry {
            name: name.to_string(),
            role: role_for(name).to_string(),
        }
    }

    #[test]
    fn fresh_mailbox_needs_all_standard_folders() {
        let existing = vec![entry("INBOX")];
        assert_eq!(
            missing_standard_folders(&existing),
            vec!["Drafts", "Sent", "Junk", "Trash"]
        );
    }

    #[test]
    fn complete_mailbox_needs_none() {
        let existing = vec![
            entry("INBOX"),
            entry("Drafts"),
            entry("Sent"),
            entry("Junk"),
            entry("Trash"),
        ];
        assert!(missing_standard_folders(&existing).is_empty());
    }

    #[test]
    fn alternate_role_names_satisfy_the_role() {
        // Spam/Sent Items/Deleted Items already serve junk/sent/trash, so
        // only Drafts is created — no duplicate empty Junk beside Spam.
        let existing = vec![
            entry("INBOX"),
            entry("Spam"),
            entry("Sent Items"),
            entry("Deleted Items"),
        ];
        assert_eq!(missing_standard_folders(&existing), vec!["Drafts"]);
    }

    #[test]
    fn case_variant_names_satisfy_the_role() {
        let existing = vec![entry("INBOX"), entry("junk"), entry("SENT")];
        assert_eq!(missing_standard_folders(&existing), vec!["Drafts", "Trash"]);
    }
}

// ---------- external IMAP source import (F-027 IMAP-source V1) ----------
//
// Copies one folder from a user-supplied external IMAP server into a local
// mailbox. The source is opened read-only (EXAMINE) and bodies are read
// with BODY.PEEK, so importing never marks source mail read, moves it, or
// deletes it. FLAGS and INTERNALDATE are carried to the local APPEND by
// the caller's `on_message` closure.
//
// SSRF posture: only ports 993 (implicit TLS) and 143 (STARTTLS) are
// dialled, the hostname is resolved once and every answer must be a
// public address, and the TCP connection is pinned to a validated IP
// while TLS still verifies the original hostname. Plain-text IMAP is
// never attempted: 143 must complete STARTTLS before LOGIN.
//
// Test-only escape hatch: when BOTH `AFFINMAIL_IMPORT_TEST_MODE=1` and
// `AFFINMAIL_IMPORT_TEST_HOSTS` (comma-separated exact hostnames) are set
// in the process environment, a listed host may resolve to a private
// address and its TLS certificate is not verified. That exists solely so
// the internal test can import from the local Dovecot (self-signed cert,
// loopback). Both variables are unset by default and must never be set
// in production.

/// Why an external import failed, kept coarse so the API can answer with
/// generic errors that reveal nothing about the target network.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExternalError {
    /// DNS, SSRF policy, TCP, TLS, or STARTTLS failure.
    Connect,
    /// The source server rejected the username/password.
    Login,
    /// The source folder could not be opened read-only.
    Folder,
    /// Listing/fetching messages from the source failed.
    Fetch,
}

/// One message read from the external source, ready to APPEND locally.
pub struct ExternalMessage {
    pub raw: Vec<u8>,
    /// IMAP flag atoms (`\Seen`, `\Flagged`, custom keywords).
    pub flags: Vec<String>,
    /// Source INTERNALDATE as RFC 3339, when the server reported one.
    pub internal_date: Option<String>,
    /// Message-ID without angle brackets, empty when absent.
    pub message_id: String,
}

#[derive(Default)]
pub struct ExternalStats {
    /// Messages present in the source folder at EXAMINE time.
    pub source_total: usize,
    pub scanned: usize,
    pub imported: usize,
    pub skipped_duplicates: usize,
    pub errors_total: usize,
    /// (message-id or dedup key, error) — capped, see `errors_total`.
    pub errors: Vec<(String, String)>,
    pub limit_reached: bool,
    pub timed_out: bool,
}

const EXTERNAL_CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);
const EXTERNAL_IO_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);
const EXTERNAL_DNS_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);
const EXTERNAL_META_CHUNK: usize = 100;
const EXTERNAL_ERROR_CAP: usize = 100;

/// True only for a globally routable unicast address. Everything else —
/// private, loopback, link-local, CGNAT, documentation, benchmarking,
/// multicast, reserved — is refused for external import.
pub fn is_public_ip(ip: std::net::IpAddr) -> bool {
    use std::net::IpAddr;
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, c, _] = v4.octets();
            !(a == 0                                   // "this host" /8
                || a == 10                             // private /8
                || a == 127                            // loopback /8
                || (a == 100 && (64..=127).contains(&b)) // CGNAT 100.64/10
                || (a == 169 && b == 254)              // link-local /16
                || (a == 172 && (16..=31).contains(&b)) // private /12
                || (a == 192 && b == 0 && c == 0)      // 192.0.0.0/24 special
                || (a == 192 && b == 0 && c == 2)      // TEST-NET-1
                || (a == 192 && b == 88 && c == 99)    // 6to4 relay (deprecated)
                || (a == 192 && b == 168)              // private /16
                || (a == 198 && (b == 18 || b == 19))  // benchmarking /15
                || (a == 198 && b == 51 && c == 100)   // TEST-NET-2
                || (a == 203 && b == 0 && c == 113)    // TEST-NET-3
                || a >= 224) // multicast /4 + reserved /4 (incl. broadcast)
        }
        IpAddr::V6(v6) => {
            let seg = v6.segments();
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_public_ip(IpAddr::V4(v4));
            }
            // Only global unicast 2000::/3, minus special-purpose blocks.
            (seg[0] & 0xe000) == 0x2000
                && !(seg[0] == 0x2001 && seg[1] == 0x0db8) // documentation
                && !(seg[0] == 0x2001 && seg[1] == 0x0000) // Teredo
                && !(seg[0] == 0x2001 && seg[1] == 0x0002) // benchmarking
                && seg[0] != 0x2002 // 6to4 (embeds an IPv4 we did not validate)
        }
    }
}

/// Test-only allowlist: both env vars must be set and the host must match
/// an entry exactly. Default (unset) is off.
fn test_allowlisted(host: &str) -> bool {
    if std::env::var("AFFINMAIL_IMPORT_TEST_MODE").ok().as_deref() != Some("1") {
        return false;
    }
    let Ok(list) = std::env::var("AFFINMAIL_IMPORT_TEST_HOSTS") else {
        return false;
    };
    list.split(',')
        .any(|h| h.trim().eq_ignore_ascii_case(host))
}

/// Resolve `host` once, enforce the SSRF policy on every answer, and pin
/// the connection to one validated address (IPv4 preferred).
fn resolve_pinned(host: &str, port: u16, allow_private: bool) -> Result<std::net::SocketAddr, ExternalError> {
    let host_owned = host.to_string();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let addrs: Vec<std::net::SocketAddr> = (host_owned.as_str(), port)
            .to_socket_addrs()
            .map(|it| it.collect())
            .unwrap_or_default();
        let _ = tx.send(addrs);
    });
    let mut addrs = rx
        .recv_timeout(EXTERNAL_DNS_TIMEOUT)
        .map_err(|_| ExternalError::Connect)?;
    if addrs.is_empty() {
        return Err(ExternalError::Connect);
    }
    if !allow_private && addrs.iter().any(|a| !is_public_ip(a.ip())) {
        // Mixed public/private answers are a rebinding smell: refuse all.
        return Err(ExternalError::Connect);
    }
    addrs.sort_by_key(|a| if a.is_ipv4() { 0 } else { 1 });
    Ok(addrs[0])
}

fn connect_external(
    host: &str,
    port: u16,
    username: &str,
    password: &str,
) -> Result<SessionGuard, ExternalError> {
    let allow_private = test_allowlisted(host);
    if allow_private {
        eprintln!(
            "WARNING: IMAP import test allowlist active for host {host} \
             (private address + unverified TLS). Never enable in production."
        );
    }
    let addr = resolve_pinned(host, port, allow_private)?;
    let tcp = TcpStream::connect_timeout(&addr, EXTERNAL_CONNECT_TIMEOUT)
        .map_err(|_| ExternalError::Connect)?;
    tcp.set_read_timeout(Some(EXTERNAL_IO_TIMEOUT))
        .and_then(|_| tcp.set_write_timeout(Some(EXTERNAL_IO_TIMEOUT)))
        .map_err(|_| ExternalError::Connect)?;

    let mut builder = native_tls::TlsConnector::builder();
    builder.min_protocol_version(Some(native_tls::Protocol::Tlsv12));
    if allow_private {
        // Local Dovecot test instance only (see module note above).
        builder
            .danger_accept_invalid_certs(true)
            .danger_accept_invalid_hostnames(true);
    }
    let tls = builder.build().map_err(|_| ExternalError::Connect)?;

    let client = if port == 993 {
        // Implicit TLS; `host` is the SNI + certificate hostname even
        // though TCP went to the pinned IP.
        let stream = tls.connect(host, tcp).map_err(|_| ExternalError::Connect)?;
        let mut client = imap::Client::new(stream);
        client.read_greeting().map_err(|_| ExternalError::Connect)?;
        client
    } else {
        // 143: plain greeting, then STARTTLS must succeed before LOGIN.
        let mut plain = imap::Client::new(tcp);
        plain.read_greeting().map_err(|_| ExternalError::Connect)?;
        plain.secure(host, &tls).map_err(|_| ExternalError::Connect)?
    };
    let session = client
        .login(username, password)
        .map_err(|_| ExternalError::Login)?;
    Ok(SessionGuard::new(session))
}

/// Message-ID from a header block (handles folded continuation lines).
fn parse_message_id_header(headers: &[u8]) -> String {
    let text = String::from_utf8_lossy(headers);
    let mut unfolded = String::new();
    for line in text.lines() {
        if line.starts_with(' ') || line.starts_with('\t') {
            unfolded.push(' ');
            unfolded.push_str(line.trim());
        } else {
            if !unfolded.is_empty() {
                unfolded.push('\n');
            }
            unfolded.push_str(line);
        }
    }
    for line in unfolded.lines() {
        if let Some((name, value)) = line.split_once(':') {
            if name.trim().eq_ignore_ascii_case("message-id") {
                let v = value.trim();
                if let (Some(a), Some(b)) = (v.find('<'), v.find('>')) {
                    if b > a {
                        return v[a + 1..b].trim().to_string();
                    }
                }
                return v.to_string();
            }
        }
    }
    String::new()
}

/// Flags worth preserving on APPEND. `\Recent`/`\MayCreate` cannot be set
/// by a client; unknown system flags are dropped rather than guessed.
fn preservable_flags(flags: &[imap::types::Flag]) -> Vec<String> {
    flags
        .iter()
        .map(flag_name)
        .filter(|f| f != "\\Recent" && f != "\\MayCreate" && imap_flag(f).is_some())
        .collect()
}

/// All Message-IDs (lowercased) already anywhere in the local mailbox,
/// for import dedup. Headers only, chunked; bounded by `deadline`.
pub fn existing_message_ids_blocking(
    email: &str,
    password: &str,
    deadline: std::time::Instant,
) -> Result<std::collections::HashSet<String>, String> {
    let mut ids = std::collections::HashSet::new();
    let mut s = checkout(email, password)?;
    let names = s
        .list(Some(""), Some("*"))
        .map_err(|e| format!("imap list: {e}"))?;
    for entry in folder_entries(&names) {
        if std::time::Instant::now() >= deadline {
            return Err("dedup scan timed out".to_string());
        }
        if s.select_valid(&entry.name).is_err() {
            continue;
        }
        let Ok(uids) = s.uid_search("ALL") else {
            continue;
        };
        let mut uids: Vec<u32> = uids.into_iter().collect();
        uids.sort_unstable();
        for chunk in uids.chunks(200) {
            if std::time::Instant::now() >= deadline {
                return Err("dedup scan timed out".to_string());
            }
            let set = chunk
                .iter()
                .map(|u| u.to_string())
                .collect::<Vec<_>>()
                .join(",");
            let Ok(fetches) = s.uid_fetch(&set, "(UID BODY.PEEK[HEADER.FIELDS (MESSAGE-ID)])")
            else {
                continue;
            };
            for fetch in fetches.iter() {
                if let Some(header) = fetch.header() {
                    let id = parse_message_id_header(header);
                    if !id.is_empty() {
                        ids.insert(id.to_lowercase());
                    }
                }
            }
        }
    }
    Ok(ids)
}

/// Blocking APPEND preserving flags/internal date, for use inside the
/// external-import callback (already on a blocking thread).
pub fn append_message_full_blocking(
    email: &str,
    password: &str,
    folder: &str,
    content: &[u8],
    flags: &[String],
    date_rfc3339: Option<&str>,
) -> Result<u32, String> {
    append_full_b(email, password, folder, content, flags, date_rfc3339)
}

/// Stream one external folder into `on_message`, oldest first, stopping
/// after `limit` imported messages. Duplicates (Message-ID already in
/// `existing_ids` or seen this run) and messages over `max_message_bytes`
/// are skipped without counting toward the limit, so re-running the same
/// import makes progress through a large folder. Blocking: call from
/// `spawn_blocking` only.
#[allow(clippy::too_many_arguments)]
pub fn import_external_blocking<F>(
    host: &str,
    port: u16,
    username: &str,
    password: &str,
    source_folder: &str,
    limit: usize,
    max_message_bytes: usize,
    deadline: std::time::Instant,
    existing_ids: &std::collections::HashSet<String>,
    mut on_message: F,
) -> Result<ExternalStats, ExternalError>
where
    F: FnMut(&ExternalMessage) -> Result<(), String>,
{
    let mut stats = ExternalStats::default();
    let mut s = connect_external(host, port, username, password)?;
    let mailbox = s
        .examine(source_folder)
        .map_err(|_| ExternalError::Folder)?;
    stats.source_total = mailbox.exists as usize;
    let mut uids: Vec<u32> = s
        .uid_search("ALL")
        .map_err(|_| ExternalError::Fetch)?
        .into_iter()
        .collect();
    uids.sort_unstable();

    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let push_error = |stats: &mut ExternalStats, key: String, error: String| {
        stats.errors_total += 1;
        if stats.errors.len() < EXTERNAL_ERROR_CAP {
            stats.errors.push((key, error));
        }
    };

    'outer: for chunk in uids.chunks(EXTERNAL_META_CHUNK) {
        if stats.imported >= limit {
            stats.limit_reached = true;
            break;
        }
        if std::time::Instant::now() >= deadline {
            stats.timed_out = true;
            break;
        }
        let set = chunk
            .iter()
            .map(|u| u.to_string())
            .collect::<Vec<_>>()
            .join(",");
        let fetches = s
            .uid_fetch(
                &set,
                "(UID FLAGS INTERNALDATE RFC822.SIZE BODY.PEEK[HEADER.FIELDS (MESSAGE-ID)])",
            )
            .map_err(|_| ExternalError::Fetch)?;
        let mut metas: Vec<(u32, Vec<String>, Option<String>, u32, String)> = fetches
            .iter()
            .filter_map(|f| {
                let uid = f.uid?;
                Some((
                    uid,
                    preservable_flags(f.flags()),
                    f.internal_date()
                        .map(|d| d.to_utc().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)),
                    f.size.unwrap_or(0),
                    f.header().map(parse_message_id_header).unwrap_or_default(),
                ))
            })
            .collect();
        metas.sort_by_key(|m| m.0);

        for (uid, flags, internal_date, size, message_id) in metas {
            if stats.imported >= limit {
                stats.limit_reached = true;
                break 'outer;
            }
            if std::time::Instant::now() >= deadline {
                stats.timed_out = true;
                break 'outer;
            }
            stats.scanned += 1;
            let id_key = message_id.to_lowercase();
            if !message_id.is_empty()
                && (existing_ids.contains(&id_key) || seen.contains(&id_key))
            {
                stats.skipped_duplicates += 1;
                continue;
            }
            if size as usize > max_message_bytes {
                if !message_id.is_empty() {
                    seen.insert(id_key);
                }
                push_error(
                    &mut stats,
                    message_id.clone(),
                    "message exceeds 25MB limit".to_string(),
                );
                continue;
            }
            let body_fetch = s
                .uid_fetch(uid.to_string(), "(UID FLAGS INTERNALDATE BODY.PEEK[])")
                .map_err(|_| ExternalError::Fetch)?;
            let Some(fetch) = body_fetch.iter().find(|f| f.uid == Some(uid)) else {
                push_error(
                    &mut stats,
                    message_id.clone(),
                    "message could not be read from the source server".to_string(),
                );
                continue;
            };
            let Some(body) = fetch.body() else {
                push_error(
                    &mut stats,
                    message_id.clone(),
                    "message could not be read from the source server".to_string(),
                );
                continue;
            };
            if body.len() > max_message_bytes {
                if !message_id.is_empty() {
                    seen.insert(id_key);
                }
                push_error(
                    &mut stats,
                    message_id.clone(),
                    "message exceeds 25MB limit".to_string(),
                );
                continue;
            }
            // No Message-ID: dedup within this run by content hash.
            let hash_key = if message_id.is_empty() {
                let digest = ring::digest::digest(&ring::digest::SHA256, body);
                let hex: String = digest
                    .as_ref()
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect();
                let key = format!("sha256:{hex}");
                if seen.contains(&key) {
                    stats.skipped_duplicates += 1;
                    continue;
                }
                Some(key)
            } else {
                None
            };
            let msg = ExternalMessage {
                raw: body.to_vec(),
                // Prefer the flags/date from the body fetch (same
                // message, freshest view); fall back to the metadata.
                flags: {
                    let f = preservable_flags(fetch.flags());
                    if f.is_empty() { flags } else { f }
                },
                internal_date: fetch
                    .internal_date()
                    .map(|d| d.to_utc().to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
                    .or(internal_date),
                message_id: message_id.clone(),
            };
            match on_message(&msg) {
                Ok(()) => {
                    stats.imported += 1;
                    if !message_id.is_empty() {
                        seen.insert(id_key);
                    }
                    if let Some(key) = hash_key {
                        seen.insert(key);
                    }
                }
                Err(e) => {
                    let key = if message_id.is_empty() {
                        hash_key.unwrap_or_default()
                    } else {
                        message_id.clone()
                    };
                    push_error(&mut stats, key, format!("email import rejected: {e}"));
                }
            }
        }
    }
    Ok(stats)
}

#[cfg(test)]
mod external_import_tests {
    use super::*;
    use std::net::IpAddr;

    #[test]
    fn public_ip_policy() {
        for ip in ["8.8.8.8", "1.1.1.1", "103.161.47.14", "2606:4700:4700::1111"] {
            assert!(is_public_ip(ip.parse::<IpAddr>().unwrap()), "{ip} public");
        }
        for ip in [
            "127.0.0.1",
            "10.0.0.5",
            "172.16.0.1",
            "172.31.255.1",
            "192.168.1.1",
            "169.254.1.1",
            "100.64.0.1",
            "0.0.0.0",
            "192.0.2.1",
            "198.51.100.1",
            "203.0.113.1",
            "198.18.0.1",
            "224.0.0.1",
            "255.255.255.255",
            "::1",
            "::",
            "fe80::1",
            "fd00::1",
            "ff02::1",
            "2001:db8::1",
            "::ffff:127.0.0.1",
            "::ffff:10.0.0.1",
            "2002:7f00:1::1",
        ] {
            assert!(!is_public_ip(ip.parse::<IpAddr>().unwrap()), "{ip} blocked");
        }
        assert!(is_public_ip("::ffff:8.8.8.8".parse::<IpAddr>().unwrap()));
    }

    #[test]
    fn message_id_header_parsing() {
        assert_eq!(
            parse_message_id_header(b"Message-ID: <abc@x.example>\r\n\r\n"),
            "abc@x.example"
        );
        assert_eq!(
            parse_message_id_header(b"message-id:\r\n <folded@x.example>\r\n\r\n"),
            "folded@x.example"
        );
        assert_eq!(parse_message_id_header(b"Subject: hi\r\n\r\n"), "");
    }

    #[test]
    fn recent_flag_not_preserved() {
        use imap::types::Flag::*;
        let flags = preservable_flags(&[Seen, Flagged, Recent, MayCreate]);
        assert_eq!(flags, vec!["\\Seen".to_string(), "\\Flagged".to_string()]);
    }
}
