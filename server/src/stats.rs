//! Platform observability: mail flow, IP reputation, service health.
//!
//! A background collector (spawned from `main`) runs every 5 minutes:
//!   1. Parses new Stalwart log lines into hourly counters — global
//!      (`stats_mail_events`) and per-domain (`stats_domain_events`).
//!   2. Samples queue depth (JMAP), billing-mirror sizes, host resources
//!      and service health into `stats_samples`.
//!   3. Runs DNSBL checks for every active IP pool into `ip_rbl_checks`
//!      and refreshes `ip_pools.reputation_score`.
//!
//! The handlers here shape that data for the admin Overview
//! (`GET /api/v1/stats`) and the customer self-service panel
//! (`GET /api/v1/client/domains/{domain}/stats`). PostgreSQL credentials
//! come from Stalwart's own store config, so no extra env is needed.

use std::collections::HashMap;
use std::net::ToSocketAddrs;
use std::time::Duration;

use chrono::Utc;
use serde_json::{json, Value};
use tokio_postgres::Client;

use crate::state::AppState;
use axum::{
    body::Body,
    extract::{Request, State},
    http::{header::AUTHORIZATION, StatusCode},
    response::IntoResponse,
};

const LOG_DIR: &str = "/var/log/stalwart";
const MAIL_LOG: &str = "/var/log/mail.log";
const STATE_FILE: &str = "/var/www/affinmail/data/collector-state.json";
const STALWART_CONFIG: &str = "/etc/stalwart/config.json";
const SECRETS_FILE: &str = "/etc/stalwart/local-secrets.txt";
const BACKUP_DIR: &str = "/var/www/affinmail/backups";
pub const DEFAULT_SERVER_IP: &str = "103.161.47.14";
pub const SERVER_RDNS: &str = "mail.hostaffin.com";

pub fn server_ip() -> String {
    resolve_server_ip(std::env::var("SERVER_IP").ok().as_deref())
}

pub fn resolve_server_ip(env_val: Option<&str>) -> String {
    env_val
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(DEFAULT_SERVER_IP)
        .to_string()
}
const RBL_LISTS: [&str; 10] = [
    "zen.spamhaus.org",
    "bl.spamcop.net",
    "b.barracudacentral.org",
    "dnsbl.sorbs.net",
    "psbl.surriel.com",
    "bl.spameatingmonkey.net",
    "dnsbl-1.uceprotect.net",
    "truncate.gbudb.net",
    "bl.mailspike.net",
    "ips.backscatterer.org",
];

/* ------------------------------------------------------------------ */
/* Connections & probes                                                */
/* ------------------------------------------------------------------ */

/// Connection parameters. Preferred source is the dedicated stats role
/// in /etc/affinmail-stats.env (root-only): Stalwart's own store secret
/// in config.json is encrypted, so the platform gets its own login.
/// Parse postgres://user:pass@host:port/db into pg_params shape.
fn parse_pg_url(url: &str) -> Option<(String, u16, String, String, String)> {
    let rest = url.strip_prefix("postgres://").or_else(|| url.strip_prefix("postgresql://"))?;
    let (userinfo, hostpart) = rest.split_once('@')?;
    let (user, pass) = userinfo.split_once(':')?;
    let (hostport, db) = hostpart.split_once('/')?;
    let db = db.split(['?', '#']).next().unwrap_or("affinmail");
    let (host, port) = match hostport.split_once(':') {
        Some((h, p)) => (h.to_string(), p.parse().unwrap_or(5432)),
        None => (hostport.to_string(), 5432),
    };
    Some((host, port, db.to_string(), user.to_string(), pass.to_string()))
}

fn pg_params() -> Option<(String, u16, String, String, String)> {
    // Primary source: DATABASE_URL from the process env, like the rest of
    // the backend (the /etc/affinmail-stats.env file remains as fallback).
    if let Ok(url) = std::env::var("DATABASE_URL") {
        if let Some(parsed) = parse_pg_url(&url) {
            return Some(parsed);
        }
    }
    if let Ok(raw) = std::fs::read_to_string("/etc/affinmail-stats.env") {
        let get = |key: &str| {
            raw.lines().find_map(|line| {
                line.split_once('=')
                    .filter(|(k, _)| k.trim() == key)
                    .map(|(_, v)| v.trim().to_string())
            })
        };
        if let (Some(user), Some(pass)) = (get("AFFINMAIL_PG_USER"), get("AFFINMAIL_PG_PASSWORD")) {
            return Some((
                get("AFFINMAIL_PG_HOST").unwrap_or_else(|| "127.0.0.1".to_string()),
                get("AFFINMAIL_PG_PORT")
                    .and_then(|p| p.parse().ok())
                    .unwrap_or(5432),
                get("AFFINMAIL_PG_DB").unwrap_or_else(|| "affinmail".to_string()),
                user,
                pass,
            ));
        }
    }
    let raw = std::fs::read_to_string(STALWART_CONFIG).ok()?;
    let v: Value = serde_json::from_str(&raw).ok()?;
    let host = match v.get("host")? {
        Value::String(s) => s.clone(),
        Value::Array(a) => a.first()?.as_str()?.to_string(),
        _ => return None,
    };
    let port = v.get("port").and_then(|p| p.as_u64()).unwrap_or(5432) as u16;
    let db = v.get("database")?.as_str()?.to_string();
    let user = v.get("authUsername")?.as_str()?.to_string();
    // Only usable when the stored secret is a plain string.
    let pass = v.get("authSecret")?.as_str()?.to_string();
    Some((host, port, db, user, pass))
}

pub async fn pg_connect() -> Option<Client> {
    let (host, port, db, user, pass) = pg_params()?;
    let esc = pass.replace('\\', "\\\\").replace('\'', "\\'");
    let conn = format!(
        "host={} port={} dbname={} user={} password='{}' connect_timeout=5",
        host, port, db, user, esc
    );
    let (client, connection) = tokio_postgres::connect(&conn, tokio_postgres::NoTls)
        .await
        .ok()?;
    tokio::spawn(async move {
        let _ = connection.await;
    });
    Some(client)
}

pub(crate) fn stalwart_admin() -> Option<(String, String)> {
    let raw = std::fs::read_to_string(SECRETS_FILE).ok()?;
    let (mut user, mut pass) = (None, None);
    for line in raw.lines() {
        if let Some((k, val)) = line.split_once('=') {
            match k.trim() {
                "ADMIN_USER" => user = Some(val.trim().to_string()),
                "ADMIN_PASSWORD" => pass = Some(val.trim().to_string()),
                _ => {}
            }
        }
    }
    Some((user?, pass?))
}

/// Generic Stalwart admin call over JMAP (`urn:stalwart:jmap`).
/// `method_calls` is the raw methodCalls array; returns methodResponses[0][1]
/// (the first response's arguments), or None when Stalwart is unreachable.
pub async fn stalwart_jmap(method_calls: Value) -> Option<Value> {
    let (user, pass) = stalwart_admin()?;
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(8))
        .build()
        .ok()?;
    let body = json!({
        "using": ["urn:ietf:params:jmap:core", "urn:stalwart:jmap"],
        "methodCalls": method_calls,
    });
    let resp = client
        .post("http://127.0.0.1:8080/jmap")
        .basic_auth(&user, Some(&pass))
        .json(&body)
        .send()
        .await
        .ok()?;
    let v: Value = resp.json().await.ok()?;
    v.get("methodResponses")?.get(0)?.get(1).cloned()
}

/// Live queue depth + first items from Stalwart over JMAP.
async fn jmap_queue() -> Option<(i64, Vec<Value>)> {
    let r = stalwart_jmap(json!([["x:QueuedMessage/query", {"calculateTotal": true}, "0"]])).await?;
    let total = r.get("total")?.as_i64()?;
    let ids: Vec<String> = r
        .get("ids")?
        .as_array()?
        .iter()
        .filter_map(|i| i.as_str().map(|s| s.to_string()))
        .take(5)
        .collect();
    let mut items = Vec::new();
    if !ids.is_empty() {
        if let Some(list) = stalwart_jmap(json!([["x:QueuedMessage/get", {"ids": ids}, "0"]]))
            .await
            .and_then(|v2| {
                v2.get("list")
                    .and_then(|l| l.as_array())
                    .cloned()
            })
        {
            for it in list {
                items.push(map_queue_item(&it));
            }
        }
    }
    Some((total, items))
}

fn map_queue_item(it: &Value) -> Value {
    let to = it
        .get("recipients")
        .and_then(|r| r.as_array())
        .and_then(|a| a.first())
        .map(|r| {
            if let Some(s) = r.as_str() {
                s.to_string()
            } else {
                r.get("address")
                    .or_else(|| r.get("email"))
                    .and_then(|s| s.as_str())
                    .unwrap_or_default()
                    .to_string()
            }
        })
        .unwrap_or_default();
    json!({
        "id": it.get("id").cloned().unwrap_or(Value::Null),
        "from": it.get("sender").or_else(|| it.get("from")).and_then(|s| s.as_str()).unwrap_or_default(),
        "to": to,
        "subject": it.get("subject").and_then(|s| s.as_str()).unwrap_or_default(),
        "sizeBytes": it.get("size").and_then(|s| s.as_i64()).unwrap_or(0),
        "nextRetry": it.get("nextRetry").cloned().unwrap_or(Value::Null),
        "retries": it.get("retryCount").and_then(|s| s.as_i64()).unwrap_or(0),
    })
}

/// Live mail-stack probe: Postfix (SMTP) + Dovecot (IMAP) + Rspamd.
/// Stalwart is no longer part of the stack, so health must not probe it.
async fn probe_mail() -> bool {
    systemctl_active("postfix.service").await
        && systemctl_active("dovecot.service").await
        && (systemctl_active("rspamd.service").await || rspamd_alive().await)
}

/// Public wrappers so admin routes can reuse the collector's probes.
pub async fn probe_mail_public() -> bool {
    probe_mail().await
}

pub async fn probe_redis_public() -> bool {
    probe_redis().await
}

pub async fn pg_ok() -> bool {
    pg_connect().await.is_some()
}

pub fn disk_total_bytes() -> i64 {
    disk_space().0
}

pub fn disk_free_bytes() -> i64 {
    disk_space().1
}

pub fn load_avg_public() -> [f64; 3] {
    load_avg()
}

pub fn uptime_sec_public() -> i64 {
    uptime_sec()
}

/// Forward-confirmed reverse DNS: does the PTR hostname resolve back to the IP?
pub struct FcrDns {
    pub matches: bool,
    pub a_record: Option<String>,
}

pub async fn forward_confirm(ip: &str, ptr: &str) -> FcrDns {
    let ptr = ptr.to_string();
    let a = tokio::task::spawn_blocking(move || {
        (ptr.as_str(), 0u16)
            .to_socket_addrs()
            .ok()
            .and_then(|mut it| it.next())
            .map(|addr| addr.ip().to_string())
    })
    .await
    .ok()
    .flatten();
    FcrDns {
        matches: a.as_deref() == Some(ip),
        a_record: a,
    }
}

async fn probe_redis() -> bool {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let work = async {
        let mut s = tokio::net::TcpStream::connect("127.0.0.1:6379").await.ok()?;
        // Redis runs with requirepass; AUTH first when a password is
        // configured, otherwise PING answers -NOAUTH and the probe
        // reported a healthy Redis as down (svc_redis stuck at 0).
        if let Ok(pw) = std::env::var("REDIS_PASSWORD") {
            if !pw.is_empty() {
                s.write_all(format!("AUTH {pw}\r\n").as_bytes()).await.ok()?;
                let mut abuf = [0u8; 16];
                let an = s.read(&mut abuf).await.ok()?;
                if !abuf[..an].starts_with(b"+OK") {
                    return None;
                }
            }
        }
        s.write_all(b"PING\r\n").await.ok()?;
        let mut buf = [0u8; 16];
        let n = s.read(&mut buf).await.ok()?;
        Some(buf[..n].starts_with(b"+PONG"))
    };
    tokio::time::timeout(Duration::from_secs(2), work)
        .await
        .ok()
        .flatten()
        .unwrap_or(false)
}

fn disk_space() -> (i64, i64) {
    let out = std::process::Command::new("df")
        .args(["-B1", "--output=size,avail", "/"])
        .output();
    if let Ok(o) = out {
        let text = String::from_utf8_lossy(&o.stdout);
        if let Some(line) = text.lines().nth(1) {
            let parts: Vec<&str> = line.split_whitespace().collect();
            if parts.len() == 2 {
                return (
                    parts[0].parse().unwrap_or(0),
                    parts[1].parse().unwrap_or(0),
                );
            }
        }
    }
    (0, 0)
}

fn mem_info() -> (i64, i64) {
    let mut total = 0i64;
    let mut avail = 0i64;
    if let Ok(text) = std::fs::read_to_string("/proc/meminfo") {
        for line in text.lines() {
            if let Some(v) = line.strip_prefix("MemTotal:") {
                total = v.trim().trim_end_matches(" kB").trim().parse().unwrap_or(0);
            }
            if let Some(v) = line.strip_prefix("MemAvailable:") {
                avail = v.trim().trim_end_matches(" kB").trim().parse().unwrap_or(0);
            }
        }
    }
    (total, avail)
}

fn load_avg() -> [f64; 3] {
    if let Ok(text) = std::fs::read_to_string("/proc/loadavg") {
        let p: Vec<f64> = text
            .split_whitespace()
            .take(3)
            .filter_map(|s| s.parse().ok())
            .collect();
        if p.len() == 3 {
            return [p[0], p[1], p[2]];
        }
    }
    [0.0, 0.0, 0.0]
}

fn uptime_sec() -> i64 {
    if let Ok(text) = std::fs::read_to_string("/proc/uptime") {
        if let Some(first) = text.split_whitespace().next() {
            return first.parse::<f64>().unwrap_or(0.0) as i64;
        }
    }
    0
}

fn round1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

/* ------------------------------------------------------------------ */
/* Log parsing                                                         */
/* ------------------------------------------------------------------ */

fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            // Skip until the terminating letter of the escape sequence.
            for n in chars.by_ref() {
                if n.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn extract_event(line: &str) -> Option<String> {
    let mut rest = line;
    while let Some(open) = rest.find('(') {
        let after = &rest[open + 1..];
        if let Some(close) = after.find(')') {
            let token = &after[..close];
            if !token.is_empty()
                && token
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '-')
                && (token.contains('.') || token.starts_with("queue"))
            {
                return Some(token.to_string());
            }
        }
        rest = &rest[open + 1..];
    }
    None
}

fn extract_quoted(line: &str, key: &str) -> Option<String> {
    let pat = format!("{} = \"", key);
    let start = line.find(&pat)? + pat.len();
    let end = line[start..].find('"')? + start;
    Some(line[start..end].to_string())
}

pub(crate) fn extract_first_recipient(line: &str) -> Option<String> {
    let start = line.find("to = [\"")? + 7;
    let end = line[start..].find('"')? + start;
    Some(line[start..end].to_string())
}

pub(crate) fn addr_domain(addr: &str) -> Option<String> {
    let d = addr.rsplit('@').next()?.trim().to_lowercase();
    // Bare hostnames without a dot are noise, not mail domains.
    if d.is_empty() || !d.contains('.') {
        return None;
    }
    Some(d)
}

/// Postfix queue id of a log line, e.g. `postfix/smtp[123]: 04B10C54C7: to=<...>`.
/// Delivery lines (smtp/local/virtual/lmtp) carry only the *recipient*; the
/// sender is on the separate `postfix/qmgr[...]: <id>: from=<sender>, ...`
/// line for the same queue id, so bounce/sent attribution must join on it.
pub(crate) fn postfix_queue_id(line: &str) -> Option<&str> {
    let after = line.split("postfix/").nth(1)?;
    let rest = after.split_once("]: ")?.1;
    let id = rest.split(':').next()?;
    if id.len() >= 6 && id.chars().all(|c| c.is_ascii_alphanumeric()) {
        Some(id)
    } else {
        None
    }
}

/// Sender domain stated on this line itself: Postfix qmgr `from=<a@b>`
/// (empty `from=<>` is a DSN/null sender and yields None) or a Stalwart-style
/// `from = "a@b"`. Never falls back to the recipient — a bounce rate belongs
/// to the sending domain, not to whoever the mail was addressed to.
pub(crate) fn extract_sender_domain_from_line(line: &str) -> Option<String> {
    if let Some(start) = line.find("from=<") {
        let rest = &line[start + 6..];
        if let Some(end) = rest.find('>') {
            return addr_domain(&rest[..end]);
        }
    }
    extract_quoted(line, "from").and_then(|a| addr_domain(&a))
}

/// Streaming queue-id -> sender-domain tracker for a mail.log scan. Feed
/// every line in file order (including lines outside the counting window, so
/// a qmgr line just before the window still attributes its delivery lines);
/// `sender_domain` then resolves a delivery/bounce line to its sender.
/// Entries are dropped on `postfix/qmgr[...]: <id>: removed` so a recycled
/// queue id cannot inherit the previous message's sender.
#[derive(Default)]
pub(crate) struct SenderDomainTracker {
    by_queue_id: HashMap<String, String>,
}

impl SenderDomainTracker {
    pub(crate) fn observe(&mut self, line: &str) {
        let Some(id) = postfix_queue_id(line) else { return };
        if line.contains(": removed") {
            self.by_queue_id.remove(id);
            return;
        }
        if line.contains("from=<") {
            if let Some(dom) = extract_sender_domain_from_line(line) {
                self.by_queue_id.insert(id.to_string(), dom);
            }
        }
    }

    pub(crate) fn sender_domain(&self, line: &str) -> Option<String> {
        if let Some(dom) = extract_sender_domain_from_line(line) {
            return Some(dom);
        }
        let id = postfix_queue_id(line)?;
        self.by_queue_id.get(id).cloned()
    }
}

/// Timestamp of a mail.log line. Live rsyslog writes ISO-8601 with offset
/// (`2027-01-01T20:55:04.369991+06:00 host postfix/...`); classic syslog
/// (`Jan  1 20:55:01 host ...`, no year/zone) is accepted as UTC with the
/// current year, rolling back a year when that lands in the future.
/// Unparseable lines return None and must not be counted in a time window.
pub(crate) fn log_timestamp(line: &str) -> Option<chrono::DateTime<Utc>> {
    let first = line.split_whitespace().next()?;
    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(first) {
        return Some(dt.with_timezone(&Utc));
    }
    let mut parts = line.split_whitespace();
    let month = match parts.next()? {
        "Jan" => 1, "Feb" => 2, "Mar" => 3, "Apr" => 4, "May" => 5, "Jun" => 6,
        "Jul" => 7, "Aug" => 8, "Sep" => 9, "Oct" => 10, "Nov" => 11, "Dec" => 12,
        _ => return None,
    };
    let day: u32 = parts.next()?.parse().ok()?;
    let time = chrono::NaiveTime::parse_from_str(parts.next()?, "%H:%M:%S").ok()?;
    let now = Utc::now();
    use chrono::Datelike as _;
    let year = now.year();
    let build = |y: i32| {
        chrono::NaiveDate::from_ymd_opt(y, month, day)
            .map(|d| chrono::DateTime::<Utc>::from_naive_utc_and_offset(d.and_time(time), Utc))
    };
    let dt = build(year)?;
    if dt > now + chrono::Duration::days(1) {
        build(year - 1)
    } else {
        Some(dt)
    }
}

/// Detect postfix delivery status from a mail.log line.
fn postfix_status_kind(line: &str) -> Option<&'static str> {
    if line.contains("status=sent") {
        Some("delivered")
    } else if line.contains("status=deferred") {
        Some("deferred")
    } else if line.contains("status=bounced") {
        Some("bounced")
    } else {
        None
    }
}

/// Global counter kind for an event name (admin Overview taxonomy).
fn classify(event: &str) -> Option<&'static str> {
    match event {
        "queue.message-queued" | "queue.authenticated-message-queued" | "queue.autogenerated-queued" => {
            Some("queued")
        }
        "message-ingest.ham" => Some("delivered"),
        "message-ingest.spam" => Some("spam"),
        _ if event.starts_with("delivery.") => {
            if event.contains("fail") {
                Some("failed")
            } else if event.contains("defer") || event.contains("temp") {
                Some("deferred")
            } else if event.ends_with("delivered") {
                Some("delivered")
            } else {
                None
            }
        }
        _ => None,
    }
}

/// Classify a bounce line (status=bounced) into hard / soft / policy / abuse / none.
/// Returns one of: "hard" (permanent), "soft" (temporary / quota),
/// "policy" (rejection / blacklisting), "abuse" (spam complaint / junk report),
/// or None (e.g. auto-reply / out-of-office).
///
/// Real Postfix shape:
/// `postfix/smtp[pid]: ID: to=<a@b>, relay=..., delay=..., dsn=5.1.1,
///  status=bounced (host mx said: 550 5.1.1 <a@b>: Recipient address rejected:
///  User unknown ...)` — so classification keys off the `dsn=X.Y.Z` enhanced
/// status code first and case-insensitive phrases second. (The old exact
/// phrases like "550 user unknown" never match that line, and dsn=5.4.4
/// host/domain-not-found fell through to "soft".)
pub(crate) fn parse_bounce_kind(line: &str) -> Option<&'static str> {
    let lower = line.to_lowercase();
    // Enhanced status code dsn=<class>.<subject>.<detail>, when present.
    // It outranks phrase checks: a recipient literally named "vacation@..."
    // must not turn a dsn=5.1.1 hard bounce into an auto-reply.
    let dsn: Option<(u32, u32, u32)> = lower.split("dsn=").nth(1).and_then(|rest| {
        let mut it = rest
            .split(|c: char| !(c.is_ascii_digit() || c == '.'))
            .next()?
            .split('.');
        Some((it.next()?.parse().ok()?, it.next()?.parse().ok()?, it.next()?.parse().ok()?))
    });
    if let Some((class, subject, detail)) = dsn {
        return Some(match (class, subject, detail) {
            // 5.7.x: policy / reputation / auth rejection (SPF, DMARC, RBL).
            (5, 7, _) => "policy",
            // Mailbox-full is retryable even though the class is permanent.
            (5, 2, 2) => "soft",
            // Any other 5.x.x (5.1.1 user unknown, 5.1.2/5.4.4 domain not
            // found, 5.2.1 disabled, 5.0.0 generic permanent) is hard.
            (5, _, _) => "hard",
            // 4.x.x reached status=bounced only after the queue lifetime
            // expired (4.4.7) or a temporary failure was finalised.
            (4, _, _) => "soft",
            _ => "hard",
        });
    }
    // Explicitly NOT bounces: auto-reply / out-of-office / vacation.
    if lower.contains("auto-reply")
        || lower.contains("out-of-office")
        || lower.contains("auto_response")
        || lower.contains("vacation")
        || lower.contains("out of office")
    {
        return None;
    }
    // Spam complaints / abuse reports (recipient marked as junk).
    if lower.contains("spam report")
        || lower.contains("abuse complaint")
        || lower.contains("reported as spam")
        || lower.contains("feedback-id")
    {
        return Some("abuse");
    }
    // No dsn=: fall back to phrases / bare SMTP codes in the relay reply.
    if lower.contains("blacklisted")
        || lower.contains("blocked by policy")
        || lower.contains("spamhaus")
        || lower.contains("reputation")
        || lower.contains(" 5.7.")
    {
        return Some("policy");
    }
    if lower.contains("over quota")
        || lower.contains("mailbox full")
        || lower.contains("try later")
        || lower.contains("too many connections")
        || lower.contains("greylist")
        || lower.contains("said: 421")
        || lower.contains("said: 450")
        || lower.contains("said: 451")
        || lower.contains("said: 452")
    {
        return Some("soft");
    }
    if lower.contains("user unknown")
        || lower.contains("domain not found")
        || lower.contains("host or domain name not found")
        || lower.contains("no such user")
        || lower.contains("said: 550")
        || lower.contains("said: 551")
        || lower.contains("said: 553")
        || lower.contains("said: 554")
        || lower.contains("said: 5")
    {
        return Some("hard");
    }
    // Postfix only writes status=bounced for a permanent failure (temporary
    // failures stay status=deferred), so an unclassifiable bounce is hard,
    // not soft.
    if lower.contains("status=bounced") {
        Some("hard")
    } else {
        None
    }
}

/* ------------------------------------------------------------------ */
/* Collector                                                           */
/* ------------------------------------------------------------------ */

#[derive(Default)]
struct CollectorState {
    files: HashMap<String, u64>,
}

fn load_state() -> CollectorState {
    if let Ok(raw) = std::fs::read_to_string(STATE_FILE) {
        if let Ok(v) = serde_json::from_str::<Value>(&raw) {
            let mut files = HashMap::new();
            if let Some(obj) = v.get("files").and_then(|f| f.as_object()) {
                for (k, val) in obj {
                    if let Some(n) = val.as_u64() {
                        files.insert(k.clone(), n);
                    }
                }
            }
            return CollectorState { files };
        }
    }
    CollectorState::default()
}

fn save_state(state: &CollectorState) {
    // The data dir may not exist on a fresh deploy; without it every cycle
    // looks like a first run and global events are never counted (found at
    // the Batch 4 gate, 2026-11-28).
    let _ = std::fs::create_dir_all("/var/www/affinmail/data");
    let files: serde_json::Map<String, Value> = state
        .files
        .iter()
        .map(|(k, v)| (k.clone(), json!(v)))
        .collect();
    let _ = std::fs::write(
        STATE_FILE,
        serde_json::to_string(&json!({ "files": files })).unwrap_or_default(),
    );
}

pub async fn run_collector() {
    let mut first_run = !std::path::Path::new(STATE_FILE).exists();
    loop {
        if let Some(pg) = pg_connect().await {
            let _ = pg
                .execute(
                    "CREATE TABLE IF NOT EXISTS stats_samples (
                        id bigserial PRIMARY KEY,
                        ts timestamptz NOT NULL DEFAULT now(),
                        queue_count integer,
                        domains bigint,
                        mailboxes bigint,
                        storage_bytes bigint,
                        disk_pct bigint,
                        mem_pct bigint,
                        load1 numeric,
                        rep_score numeric,
                        svc_stalwart smallint NOT NULL DEFAULT 0,
                        svc_postfix smallint NOT NULL DEFAULT 0,
                        svc_dovecot smallint NOT NULL DEFAULT 0,
                        svc_rspamd smallint NOT NULL DEFAULT 0,
                        svc_pg smallint NOT NULL DEFAULT 0,
                        svc_redis smallint NOT NULL DEFAULT 0
                    )",
                    &[],
                )
                .await;
            let _ = pg
                .execute(
                    "CREATE TABLE IF NOT EXISTS stats_mail_events (
                        hour timestamptz NOT NULL,
                        kind text NOT NULL,
                        count bigint NOT NULL DEFAULT 0,
                        PRIMARY KEY (hour, kind)
                    )",
                    &[],
                )
                .await;
            let _ = pg
                .execute(
                    "ALTER TABLE stats_samples ADD COLUMN IF NOT EXISTS svc_postfix smallint NOT NULL DEFAULT 0",
                    &[],
                )
                .await;
            let _ = pg
                .execute(
                    "ALTER TABLE stats_samples ADD COLUMN IF NOT EXISTS svc_dovecot smallint NOT NULL DEFAULT 0",
                    &[],
                )
                .await;
            let _ = pg
                .execute(
                    "ALTER TABLE stats_samples ADD COLUMN IF NOT EXISTS svc_rspamd smallint NOT NULL DEFAULT 0",
                    &[],
                )
                .await;
            collect_logs(&pg, first_run).await;
            collect_sample(&pg).await;
            collect_rbl(&pg).await;
            // Auto-sync maildir usage to DB (best-effort measurement, no mail deletion).
            let _ = crate::provision_db::sync_mailbox_usage(&pg).await;
        }
        first_run = false;
        tokio::time::sleep(Duration::from_secs(300)).await;
    }
}

async fn collect_logs(pg: &Client, first_run: bool) {
    let _ = pg
        .execute(
            "CREATE TABLE IF NOT EXISTS stats_domain_events (
                hour timestamptz NOT NULL,
                domain text NOT NULL,
                kind text NOT NULL,
                count integer NOT NULL DEFAULT 0,
                PRIMARY KEY (hour, domain, kind)
            )",
            &[],
        )
        .await;

    let mut state = load_state();
    let mut global: HashMap<(String, &'static str), i64> = HashMap::new();
    let mut domain: HashMap<(String, String, &'static str), i64> = HashMap::new();

    let name = "mail.log".to_string();
    let path = MAIL_LOG.to_string();
    let data = match std::fs::read(&path) {
        Ok(d) => d,
        Err(_) => Vec::new(),
    };
    let size = data.len() as u64;
    let stored = state.files.get(&name).copied();
        // On the very first run the global counters for these lines are
        // already in PostgreSQL (the previous collector wrote them), so
        // global parsing starts at EOF — but per-domain history is new,
        // so domain parsing backfills the whole file once.
        let (global_from, domain_from) = match stored {
            Some(off) if off <= size => (off, off),
            _ if first_run => (size, 0),
            _ => (0, 0),
        };

        let parse_range = |from: u64, global_side: bool, domain_side: bool,
                           global: &mut HashMap<(String, &'static str), i64>,
                           domain: &mut HashMap<(String, String, &'static str), i64>| {
            if from >= size {
                return;
            }
            let text = String::from_utf8_lossy(&data[from as usize..]);
            for raw_line in text.lines() {
                let line = strip_ansi(raw_line);
                if line.len() < 20 || !line.starts_with("20") {
                    continue;
                }
                // Bucket by the line's real UTC hour: the log timestamp
                // carries +06:00, and labelling the local hour as "Z"
                // shifted every bucket by +6h.
                let hour = line
                    .split_whitespace()
                    .next()
                    .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok())
                    .map(|dt| dt.with_timezone(&chrono::Utc).format("%Y-%m-%dT%H:00:00Z").to_string())
                    .unwrap_or_else(|| format!("{}:00:00Z", &line[..13]));
                // Postfix lines carry no Stalwart event: classify them FIRST
                // (GLM review, 2026-11-28: behind the extract_event gate this
                // branch was unreachable, so delivered/deferred/bounced were
                // never counted on the Postfix stack).
                if let Some(kind) = postfix_status_kind(&line) {
                    if global_side {
                        *global.entry((hour.clone(), kind)).or_insert(0) += 1;
                    }
                    if domain_side {
                        // Postfix writes the recipient as to=<addr>; the
                        // Stalwart-format extractor does not match it.
                        let rcpt = line
                            .split("to=<")
                            .nth(1)
                            .and_then(|r| r.split('>').next())
                            .map(|a| a.to_string())
                            .or_else(|| extract_first_recipient(&line));
                        if let Some(d) = rcpt.and_then(|a| addr_domain(&a)) {
                            *domain.entry((hour.clone(), d, kind)).or_insert(0) += 1;
                        }
                    }
                    continue;
                }
                let event = match extract_event(&line) {
                    Some(e) => e,
                    None => continue,
                };
                if global_side {
                    if let Some(kind) = classify(&event) {
                        *global.entry((hour.clone(), kind)).or_insert(0) += 1;
                    }
                }
                if domain_side {
                    let from_d = extract_quoted(&line, "from")
                        .and_then(|a| addr_domain(&a));
                    let to_d = extract_first_recipient(&line)
                        .and_then(|a| addr_domain(&a));
                    let (dom, kind): (Option<String>, Option<&'static str>) = match event.as_str() {
                        "queue.message-queued"
                        | "queue.authenticated-message-queued"
                        | "queue.autogenerated-queued" => (from_d.clone(), Some("sent")),
                        "message-ingest.ham" => (to_d.clone(), Some("received")),
                        "message-ingest.spam" => (to_d.clone(), Some("spam")),
                        _ if event.starts_with("delivery.") => {
                            if event.contains("fail") {
                                (from_d.clone(), Some("failed"))
                            } else if event.contains("defer") || event.contains("temp") {
                                (from_d.clone(), Some("deferred"))
                            } else if event.ends_with("delivered") {
                                (from_d.clone(), Some("delivered"))
                            } else {
                                (None, None)
                            }
                        }
                        _ => (None, None),
                    };
                    if let (Some(d), Some(k)) = (dom, kind) {
                        *domain.entry((hour, d, k)).or_insert(0) += 1;
                    }
                }
            }
        };

        if first_run && stored.is_none() {
            parse_range(domain_from, false, true, &mut global, &mut domain);
            parse_range(global_from, true, false, &mut global, &mut domain);
        } else {
            parse_range(global_from, true, true, &mut global, &mut domain);
        }
        state.files.insert(name, size);

    for ((hour, kind), count) in &global {
        let ts = chrono::DateTime::parse_from_rfc3339(hour)
            .map(|t| t.with_timezone(&Utc))
            .unwrap_or_else(|_| Utc::now());
        if let Err(e) = pg
            .execute(
                "INSERT INTO stats_mail_events (hour, kind, count) VALUES ($1, $2, $3)
                 ON CONFLICT (hour, kind) DO UPDATE SET count = stats_mail_events.count + EXCLUDED.count",
                &[&ts, kind, count],
            )
            .await
        {
            eprintln!("collector: global upsert failed: {e}");
        }
    }
    for ((hour, dom, kind), count) in &domain {
        let ts = chrono::DateTime::parse_from_rfc3339(hour)
            .map(|t| t.with_timezone(&Utc))
            .unwrap_or_else(|_| Utc::now());
        if let Err(e) = pg
            .execute(
                "INSERT INTO stats_domain_events (hour, domain, kind, count) VALUES ($1, $2, $3, $4)
                 ON CONFLICT (hour, domain, kind) DO UPDATE SET count = stats_domain_events.count + EXCLUDED.count",
                &[&ts, &dom.as_str(), kind, &(*count as i32)],
            )
            .await
        {
            eprintln!("collector: domain upsert failed: {e}");
        }
    }
    save_state(&state);
}

async fn mirror_totals(pg: &Client) -> (i64, i64, i64) {
    let row = pg
        .query_one(
            "SELECT (SELECT count(*) FROM domains),
                    (SELECT count(*) FROM mailboxes),
                    (SELECT coalesce(sum(quota_used_bytes), 0)::bigint FROM mailboxes)",
            &[],
        )
        .await;
    match row {
        Ok(r) => (r.get(0), r.get(1), r.get(2)),
        Err(_) => (0, 0, 0),
    }
}

async fn systemctl_active(unit: &str) -> bool {
    match tokio::process::Command::new("systemctl")
        .arg("is-active")
        .arg(unit)
        .output()
        .await
    {
        Ok(o) => o.status.success(),
        Err(_) => false,
    }
}

async fn rspamd_alive() -> bool {
    let client = match reqwest::Client::builder()
        .timeout(Duration::from_secs(3))
        .build()
    {
        Ok(c) => c,
        Err(_) => return false,
    };
    client.get("http://127.0.0.1:11334/stat").send().await.is_ok()
}

async fn postqueue_count() -> Option<i64> {
    match tokio::process::Command::new("/usr/sbin/postqueue")
        .arg("-j")
        .output()
        .await
    {
        Ok(o) => Some(
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .filter(|l| !l.trim().is_empty())
                .count() as i64,
        ),
        Err(_) => None,
    }
}

async fn collect_sample(pg: &Client) {
    let queue_count: Option<i64> = postqueue_count().await;
    let (domains, mailboxes, storage) = mirror_totals(pg).await;
    let (disk_total, disk_free) = disk_space();
    let disk_pct: i32 = if disk_total > 0 {
        (((disk_total - disk_free) * 100) / disk_total) as i32
    } else {
        0
    };
    let (mem_total, mem_avail) = mem_info();
    let mem_pct: i32 = if mem_total > 0 {
        (((mem_total - mem_avail) * 100) / mem_total) as i32
    } else {
        0
    };
    let load1 = load_avg()[0];
    let svc_postfix = systemctl_active("postfix.service").await;
    let svc_dovecot = systemctl_active("dovecot.service").await;
    let svc_rspamd = systemctl_active("rspamd.service").await || rspamd_alive().await;
    let svc_redis = probe_redis().await;
    let ip = server_ip();
    let rep: Option<f64> = pg
        .query_one(
            "SELECT reputation_score::float8 FROM ip_pools WHERE host(ip_address) = $1",
            &[&ip],
        )
        .await
        .ok()
        .map(|r| r.get(0));
    // stats_samples columns are int / bigint / numeric / smallint, and
    // tokio-postgres has no numeric serializer — so interpolate these
    // internally-computed numbers directly (never user input).
    let num = |x: Option<f64>| x.map(|v| format!("{v}")).unwrap_or_else(|| "NULL".to_string());
    let sql = format!(
        "INSERT INTO stats_samples (queue_count, domains, mailboxes, storage_bytes, disk_pct, mem_pct, load1, rep_score, svc_stalwart, svc_postfix, svc_dovecot, svc_rspamd, svc_pg, svc_redis)
         VALUES ({}, {}, {}, {}, {}, {}, {}, {}, {}, {}, {}, {}, 1, {})",
        num(queue_count.map(|q| q as f64)),
        domains,
        mailboxes,
        storage,
        disk_pct,
        mem_pct,
        load1,
        num(rep),
        0, // svc_stalwart deprecated
        if svc_postfix { 1 } else { 0 },
        if svc_dovecot { 1 } else { 0 },
        if svc_rspamd { 1 } else { 0 },
        if svc_redis { 1 } else { 0 },
    );
    if let Err(e) = pg.execute(&sql, &[]).await {
        eprintln!("collector: sample insert failed: {e}");
    }
}

async fn collect_rbl(pg: &Client) {
    // Make sure the server's own sending IP has a pool row.
    let ip = server_ip();
    let own: i64 = pg
        .query_one(
            "SELECT count(*) FROM ip_pools WHERE host(ip_address) = $1",
            &[&ip],
        )
        .await
        .map(|r| r.get(0))
        .unwrap_or(0);
    if own == 0 {
        let _ = pg
            .execute(
                "INSERT INTO ip_pools (id, ip_address, ip_version, pool_type, rdns_hostname, is_active, reputation_score)
                 VALUES (gen_random_uuid(), inet($1), 4, 'dedicated', $2, true, 99.9)",
                &[&ip, &SERVER_RDNS],
            )
            .await;
    }

    let rows = match pg
        .query("SELECT id::text, host(ip_address) FROM ip_pools WHERE is_active", &[])
        .await
    {
        Ok(r) => r,
        Err(e) => {
            eprintln!("collector: ip_pools query failed: {e}");
            return;
        }
    };
    for row in rows {
        let pool_id: String = row.get(0);
        let ip: String = row.get(1);
        let reversed = ip
            .split('.')
            .rev()
            .collect::<Vec<&str>>()
            .join(".");
        let mut listed_in: Vec<String> = Vec::new();
        for list in RBL_LISTS {
            let host = format!("{}.{}", reversed, list);
            let lookup = tokio::task::spawn_blocking(move || {
                (host.as_str(), 0u16)
                    .to_socket_addrs()
                    .ok()
                    .and_then(|mut it| it.next())
                    .map(|addr| addr.ip().to_string())
            })
            .await
            .ok()
            .flatten();
            // 127.255.255.x answers are resolver error codes, not listings.
            let (listed, code) = match lookup {
                Some(ref ip_str) if ip_str.starts_with("127.255.255.") => {
                    (false, Some(ip_str.clone()))
                }
                Some(ref ip_str) => (true, Some(ip_str.clone())),
                None => (false, None),
            };
            if listed {
                listed_in.push(list.to_string());
            }
            if let Err(e) = pg
                .execute(
                    "INSERT INTO ip_rbl_checks (ip_id, rbl_provider, is_listed, response_code) VALUES (($1 || '')::uuid, $2, $3, $4)",
                    &[&pool_id, &list, &listed, &code],
                )
                .await
            {
                eprintln!("collector: rbl check insert failed: {e:?}");
            }
        }
        let score = (99.9 - 25.0 * listed_in.len() as f64).clamp(0.0, 99.9);
        let blacklisted = !listed_in.is_empty();
        // blacklist_details is jsonb — pass a JSON value, not a string.
        let details: Option<Value> = if blacklisted {
            Some(json!(listed_in))
        } else {
            None
        };
        if let Err(e) = pg
            .execute(
                "UPDATE ip_pools SET reputation_score = $1::float8::numeric, is_blacklisted = $2, blacklist_details = $3, updated_at = now() WHERE id = ($4 || '')::uuid",
                &[&score, &blacklisted, &details, &pool_id],
            )
            .await
        {
            eprintln!("collector: pool update failed: {e:?}");
        }
    }
}

/* ------------------------------------------------------------------ */
/* Admin Overview payload (GET /api/v1/stats)                          */
/* ------------------------------------------------------------------ */

fn last_backup() -> Value {
    let mut best: Option<(std::time::SystemTime, String, u64)> = None;
    if let Ok(entries) = std::fs::read_dir(BACKUP_DIR) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if !name.ends_with(".sql.gz") {
                continue;
            }
            if let Ok(meta) = e.metadata() {
                let mtime = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
                if best.as_ref().map(|(t, _, _)| mtime > *t).unwrap_or(true) {
                    best = Some((mtime, name, meta.len()));
                }
            }
        }
    }
    match best {
        Some((t, name, size)) => {
            let at: chrono::DateTime<Utc> = t.into();
            json!({ "file": name, "sizeBytes": size, "at": at.to_rfc3339() })
        }
        None => Value::Null,
    }
}

fn empty_history() -> Value {
    json!({
        "mailDaily": [],
        "queueSeries": [],
        "repSeries": [],
        "uptime24h": { "mail": null, "postgres": null, "redis": null },
        "ips": []
    })
}

/// F-016: per-IP listing history from ip_rbl_checks (last 7 days).
async fn rbl_history(pg: &Client) -> Vec<Value> {
    let mut out = Vec::new();
    if let Ok(rows) = pg
        .query(
            "SELECT host(p.ip_address), c.rbl_provider,
                    to_char(min(c.checked_at) AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"'),
                    to_char(max(c.checked_at) AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"'),
                    count(*)::bigint
             FROM ip_rbl_checks c JOIN ip_pools p ON p.id = c.ip_id
             WHERE c.is_listed AND c.checked_at > now() - interval '7 days'
             GROUP BY 1, 2 ORDER BY 1, 2",
            &[],
        )
        .await
    {
        for r in rows {
            out.push(json!({
                "ip": r.get::<_, String>(0),
                "provider": r.get::<_, String>(1),
                "listedAt": r.get::<_, String>(2),
                "lastSeen": r.get::<_, String>(3),
                "checks": r.get::<_, i64>(4)
            }));
        }
    }
    out
}

/// F-020: outbound TLS version breakdown parsed from Stalwart logs into
/// stats_mail_events-like counts. Returns per-version connection counts for
/// the last 7 days; parsed live from the log files the collector already reads.
fn tls_breakdown() -> Vec<Value> {
    let mut counts: HashMap<String, i64> = HashMap::new();
    let today = Utc::now().format("%Y-%m-%d").to_string();
    let yesterday = (Utc::now() - chrono::Duration::days(1))
        .format("%Y-%m-%d")
        .to_string();
    for day in [yesterday, today] {
        let path = format!("{}/stalwart.log.{}", LOG_DIR, day);
        let data = match std::fs::read(&path) {
            Ok(d) => d,
            Err(_) => continue,
        };
        let text = String::from_utf8_lossy(&data);
        for line in text.lines() {
            let line = strip_ansi(line);
            if !line.contains("(tls.handshake)") {
                continue;
            }
            // Version arrives as version = "TLSv1_3".
            if let Some(v) = extract_quoted(&line, "version") {
                *counts.entry(v).or_insert(0) += 1;
            }
        }
    }
    let mut out: Vec<Value> = counts
        .into_iter()
        .map(|(version, connections)| json!({ "version": version, "connections": connections }))
        .collect();
    out.sort_by(|a, b| {
        b.get("connections")
            .and_then(|v| v.as_i64())
            .unwrap_or(0)
            .cmp(&a.get("connections").and_then(|v| v.as_i64()).unwrap_or(0))
    });
    out
}

pub async fn admin_stats(state: &AppState) -> Value {
    let pg = match pg_connect().await {
        Some(p) => p,
        None => {
            return json!({
                "overview": {
                    "total_domains": state.domains.read().unwrap().len(),
                    "total_mailboxes": state.mailboxes.read().unwrap().len(),
                    "queue_depth": state.queue.read().unwrap().len(),
                    "ip_pools_count": state.ip_pools.read().unwrap().len()
                },
                "history": empty_history(),
                "byDomain": [],
                "topMailboxes": [],
                "recentMailboxes": [],
                "recentDomains": [],
                "newMailboxes7d": 0,
                "queue": { "count": 0, "items": [] },
                "server": { "diskTotal": 0, "diskFree": 0, "memTotalKb": 0, "memAvailKb": 0, "load": [0.0, 0.0, 0.0], "uptimeSec": 0 },
                "lastBackup": Value::Null
            });
        }
    };

    // --- mail flow, last 8 Dhaka days ---------------------------------
    let mut per_day: HashMap<String, HashMap<String, i64>> = HashMap::new();
    if let Ok(rows) = pg
        .query(
            "SELECT to_char((hour + interval '6 hours')::date, 'YYYY-MM-DD') AS day, kind, sum(count)::bigint AS c
             FROM stats_mail_events WHERE hour >= now() - interval '9 days' GROUP BY 1, 2",
            &[],
        )
        .await
    {
        for r in rows {
            let day: String = r.get(0);
            let kind: String = r.get(1);
            let c: i64 = r.get(2);
            *per_day.entry(day).or_default().entry(kind).or_insert(0) += c;
        }
    }
    let today_dhaka = (Utc::now() + chrono::Duration::hours(6)).date_naive();
    let mut mail_daily: Vec<Value> = Vec::new();
    for back in (0..8).rev() {
        let day = (today_dhaka - chrono::Duration::days(back)).format("%Y-%m-%d").to_string();
        let kinds = per_day.get(&day);
        let get = |k: &str| kinds.and_then(|m| m.get(k)).copied().unwrap_or(0);
        let (queued, delivered, failed, deferred, spam) = (
            get("queued"),
            get("delivered"),
            get("failed"),
            get("deferred"),
            get("spam"),
        );
        let rate = if delivered + failed > 0 {
            json!(round1(delivered as f64 * 100.0 / (delivered + failed) as f64))
        } else {
            Value::Null
        };
        mail_daily.push(json!({
            "day": day, "queued": queued, "delivered": delivered,
            "failed": failed, "deferred": deferred, "spam": spam, "rate": rate
        }));
    }
    let today_kinds = per_day
        .get(&today_dhaka.format("%Y-%m-%d").to_string())
        .cloned()
        .unwrap_or_default();

    // --- mailbox activity: daily creations, last 8 Dhaka days ----------
    let mut per_mb_day: HashMap<String, i64> = HashMap::new();
    if let Ok(rows) = pg
        .query(
            "SELECT to_char((created_at + interval '6 hours')::date, 'YYYY-MM-DD') AS day, count(*)::bigint AS c
             FROM mailboxes WHERE created_at >= now() - interval '9 days'
             GROUP BY 1 ORDER BY 1",
            &[],
        )
        .await
    {
        for r in rows {
            let day: String = r.get(0);
            let c: i64 = r.get(1);
            *per_mb_day.entry(day).or_insert(0) += c;
        }
    }
    let mut mailbox_daily: Vec<Value> = Vec::new();
    for back in (0..8).rev() {
        let day = (today_dhaka - chrono::Duration::days(back)).format("%Y-%m-%d").to_string();
        let c = per_mb_day.get(&day).copied().unwrap_or(0);
        mailbox_daily.push(json!({ "day": day, "created": c }));
    }

    // --- queue + service series, last 25h ------------------------------
    let mut queue_series: Vec<Value> = Vec::new();
    if let Ok(rows) = pg
        .query(
            "SELECT to_char(ts AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS ts,
                    queue_count, svc_postfix, svc_dovecot, svc_rspamd, svc_pg, svc_redis
             FROM stats_samples WHERE ts > now() - interval '25 hours' ORDER BY ts",
            &[],
        )
        .await
    {
        for r in rows {
            let ts: String = r.get(0);
            let q: Option<i32> = r.get(1);
            // svc_* columns are smallint 0/1, not boolean.
            let mail_up = [2usize, 3, 4]
                .iter()
                .all(|&i| r.get::<_, Option<i16>>(i).unwrap_or(0) != 0);
            let s2: Option<i16> = r.get(5);
            let s3: Option<i16> = r.get(6);
            queue_series.push(json!({
                "ts": ts, "queue": q,
                "svc": [
                    mail_up,
                    s2.unwrap_or(0) != 0,
                    s3.unwrap_or(0) != 0
                ]
            }));
        }
    }

    // --- reputation series + 24h uptime --------------------------------
    let mut rep_series: Vec<Value> = Vec::new();
    if let Ok(rows) = pg
        .query(
            "SELECT to_char((ts + interval '6 hours')::date, 'YYYY-MM-DD') AS day, avg(rep_score)::float8 AS s
             FROM stats_samples WHERE ts > now() - interval '7 days' AND rep_score IS NOT NULL GROUP BY 1 ORDER BY 1",
            &[],
        )
        .await
    {
        for r in rows {
            let day: String = r.get(0);
            let s: f64 = r.get(1);
            rep_series.push(json!({ "ts": day, "score": round1(s) }));
        }
    }
    let mut uptime = json!({ "mail": null, "postgres": null, "redis": null });
    if let Ok(rows) = pg
        .query(
            "SELECT (avg(CASE WHEN svc_postfix <> 0 AND svc_dovecot <> 0 AND svc_rspamd <> 0 THEN 1.0 ELSE 0.0 END) * 100)::float8,
                    (avg(CASE WHEN svc_pg <> 0 THEN 1.0 ELSE 0.0 END) * 100)::float8,
                    (avg(CASE WHEN svc_redis <> 0 THEN 1.0 ELSE 0.0 END) * 100)::float8
             FROM stats_samples WHERE ts > now() - interval '24 hours'",
            &[],
        )
        .await
    {
        if let Some(r) = rows.into_iter().next() {
            let a: Option<f64> = r.get(0);
            let b: Option<f64> = r.get(1);
            let c: Option<f64> = r.get(2);
            uptime = json!({
                "mail": a.map(round1),
                "postgres": b.map(round1),
                "redis": c.map(round1)
            });
        }
    }

    // --- IP pools -------------------------------------------------------
    let mut ips: Vec<Value> = Vec::new();
    if let Ok(rows) = pg
        .query(
            "SELECT host(p.ip_address), p.reputation_score::float8, p.is_blacklisted,
                    (SELECT count(*) FROM ip_rbl_checks c WHERE c.ip_id = p.id AND c.is_listed AND c.checked_at > now() - interval '1 hour')::bigint,
                    (SELECT to_char(max(c.checked_at) AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') FROM ip_rbl_checks c WHERE c.ip_id = p.id)
             FROM ip_pools p WHERE p.is_active ORDER BY p.ip_address",
            &[],
        )
        .await
    {
        for r in rows {
            ips.push(json!({
                "ip": r.get::<_, String>(0),
                "score": round1(r.get::<_, f64>(1)),
                "blacklisted": r.get::<_, bool>(2),
                "listedNow": r.get::<_, i64>(3),
                "lastChecked": r.get::<_, Option<String>>(4)
            }));
        }
    }

    // --- storage by domain / top mailboxes ------------------------------
    // Actual usage only: mail_users.quota_used_bytes (quota_used_mb as the
    // MB-granularity fallback), never the allocated quota_mb sum.
    let _ = crate::provision_db::sync_mailbox_usage(&pg).await;
    let mut by_domain: Vec<Value> = Vec::new();
    if let Ok(rows) = pg
        .query(
            "SELECT md.domain, count(mu.id)::bigint,
                    coalesce(sum((case when mu.quota_used_bytes > 0 then mu.quota_used_bytes else mu.quota_used_mb * 1048576 end)), 0)::bigint as used_bytes,
                    md.disk_quota_mb::bigint
             FROM mail_domains md LEFT JOIN mail_users mu ON mu.domain_id = md.id
             GROUP BY md.domain, md.disk_quota_mb ORDER BY 3 DESC",
            &[],
        )
        .await
    {
        for r in rows {
            by_domain.push(json!({
                "domain": r.get::<_, String>(0),
                "mailboxes": r.get::<_, i64>(1),
                "usedBytes": r.get::<_, i64>(2),
                "quotaMb": r.get::<_, i64>(3)
            }));
        }
    }
    let mut top_mailboxes: Vec<Value> = Vec::new();
    if let Ok(rows) = pg
        .query(
            "SELECT mu.email, md.domain,
                    (case when mu.quota_used_bytes > 0 then mu.quota_used_bytes else mu.quota_used_mb * 1048576 end)::bigint,
                    mu.quota_mb::bigint
             FROM mail_users mu JOIN mail_domains md ON md.id = mu.domain_id
             ORDER BY 3 DESC LIMIT 8",
            &[],
        )
        .await
    {
        for r in rows {
            top_mailboxes.push(json!({
                "email": r.get::<_, String>(0),
                "domain": r.get::<_, String>(1),
                "usedBytes": r.get::<_, i64>(2),
                "quotaMb": r.get::<_, i64>(3)
            }));
        }
    }
    let mut recent_mailboxes: Vec<Value> = Vec::new();
    if let Ok(rows) = pg
        .query(
            "SELECT m.email, d.domain_name, to_char(m.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"')
             FROM mailboxes m JOIN domains d ON d.id = m.domain_id ORDER BY m.created_at DESC LIMIT 6",
            &[],
        )
        .await
    {
        for r in rows {
            recent_mailboxes.push(json!({
                "email": r.get::<_, String>(0),
                "domain": r.get::<_, String>(1),
                "createdAt": r.get::<_, String>(2)
            }));
        }
    }
    let mut recent_domains: Vec<Value> = Vec::new();
    if let Ok(rows) = pg
        .query(
            "SELECT domain_name, to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"')
             FROM domains ORDER BY created_at DESC LIMIT 6",
            &[],
        )
        .await
    {
        for r in rows {
            recent_domains.push(json!({
                "domain": r.get::<_, String>(0),
                "createdAt": r.get::<_, String>(1)
            }));
        }
    }
    let new_mailboxes_7d: i64 = pg
        .query_one(
            "SELECT count(*) FROM mailboxes WHERE created_at > now() - interval '7 days'",
            &[],
        )
        .await
        .map(|r| r.get(0))
        .unwrap_or(0);
    let (domains_total, mailboxes_total, storage_total) = mirror_totals(&pg).await;
    let pools_total: i64 = pg
        .query_one("SELECT count(*) FROM ip_pools WHERE is_active", &[])
        .await
        .map(|r| r.get(0))
        .unwrap_or(0);

    // --- live queue ------------------------------------------------------
    let (queue_count, queue_items) = match jmap_queue().await {
        Some((t, items)) => (t, items),
        None => {
            let last: Option<i64> = pg
                .query_one(
                    "SELECT queue_count::bigint AS queue_count FROM stats_samples ORDER BY ts DESC LIMIT 1",
                    &[],
                )
                .await
                .ok()
                .and_then(|r| r.get(0));
            (last.unwrap_or(0), Vec::new())
        }
    };

    let (disk_total, disk_free) = disk_space();
    let (mem_total, mem_avail) = mem_info();
    let load = load_avg();

    // --- F-013: warmup schedules (PostgreSQL schema already exists) -----
    let mut warmups: Vec<Value> = Vec::new();
    if let Ok(rows) = pg
        .query(
            "SELECT w.id::text, d.domain_name, host(p.ip_address), w.current_stage_day,
                    w.max_daily_limit, w.sent_today_count, w.is_completed,
                    to_char(w.updated_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"')
             FROM ip_warmup_schedules w
             JOIN domains d ON d.id = w.domain_id
             JOIN ip_pools p ON p.id = w.ip_id
             ORDER BY w.is_completed, d.domain_name LIMIT 50",
            &[],
        )
        .await
    {
        for r in rows {
            warmups.push(json!({
                "id": r.get::<_, String>(0),
                "domain": r.get::<_, String>(1),
                "ip": r.get::<_, String>(2),
                "day": r.get::<_, i32>(3),
                "dailyLimit": r.get::<_, i32>(4),
                "sentToday": r.get::<_, i32>(5),
                "completed": r.get::<_, bool>(6),
                "updatedAt": r.get::<_, String>(7)
            }));
        }
    }

    // --- F-016: RBL listing history, last 7 days ------------------------
    let rbl_events = rbl_history(&pg).await;

    json!({
        "overview": {
            "total_domains": domains_total,
            "total_mailboxes": mailboxes_total,
            "total_accounts": mailboxes_total,
            "active_users": mailboxes_total,
            "queue_depth": queue_count,
            "ip_pools_count": pools_total,
            "storage_consumed_mb": storage_total / 1_048_576,
            "emails_sent_today": today_kinds.get("queued").copied().unwrap_or(0),
            "emails_received_today": today_kinds.get("delivered").copied().unwrap_or(0)
        },
        "history": {
            "mailDaily": mail_daily,
            "mailboxDaily": mailbox_daily,
            "queueSeries": queue_series,
            "repSeries": rep_series,
            "uptime24h": uptime,
            "ips": ips,
            "tls": tls_breakdown(),
            "rblEvents": rbl_events
        },
        "warmups": warmups,
        "byDomain": by_domain,
        "topMailboxes": top_mailboxes,
        "recentMailboxes": recent_mailboxes,
        "recentDomains": recent_domains,
        "newMailboxes7d": new_mailboxes_7d,
        "queue": { "count": queue_count, "items": queue_items },
        "server": {
            "diskTotal": disk_total,
            "diskFree": disk_free,
            "memTotalKb": mem_total,
            "memAvailKb": mem_avail,
            "load": [load[0], load[1], load[2]],
            "uptimeSec": uptime_sec()
        },
        "lastBackup": last_backup()
    })
}

/* ------------------------------------------------------------------ */
/* Self-service payload (GET /api/v1/client/domains/{domain}/stats)    */
/* ------------------------------------------------------------------ */

pub async fn domain_stats(domain: &str) -> Value {
    let domain = domain.to_lowercase();
    let pg = match pg_connect().await {
        Some(p) => p,
        None => {
            return json!({
                "domain": domain,
                "days": [],
                "totals": { "sent": 0, "received": 0, "delivered": 0, "failed": 0, "deferred": 0, "spam": 0, "rate": null },
                "mailboxes": 0, "storageBytes": 0, "storageQuotaBytes": 0,
                "reputation": null
            });
        }
    };

    let mut per_day: HashMap<String, HashMap<String, i64>> = HashMap::new();
    if let Ok(rows) = pg
        .query(
            "SELECT to_char((hour + interval '6 hours')::date, 'YYYY-MM-DD') AS day, kind, sum(count)::bigint AS c
             FROM stats_domain_events WHERE domain = $1 AND hour >= now() - interval '8 days' GROUP BY 1, 2",
            &[&domain],
        )
        .await
    {
        for r in rows {
            let day: String = r.get(0);
            let kind: String = r.get(1);
            let c: i64 = r.get(2);
            *per_day.entry(day).or_default().entry(kind).or_insert(0) += c;
        }
    }
    let today_dhaka = (Utc::now() + chrono::Duration::hours(6)).date_naive();
    let mut days: Vec<Value> = Vec::new();
    let mut totals: HashMap<String, i64> = HashMap::new();
    for back in (0..7).rev() {
        let day = (today_dhaka - chrono::Duration::days(back))
            .format("%Y-%m-%d")
            .to_string();
        let kinds = per_day.get(&day);
        let get = |k: &str| kinds.and_then(|m| m.get(k)).copied().unwrap_or(0);
        let row = json!({
            "day": day,
            "sent": get("sent"),
            "received": get("received"),
            "delivered": get("delivered"),
            "failed": get("failed"),
            "deferred": get("deferred"),
            "spam": get("spam")
        });
        for k in ["sent", "received", "delivered", "failed", "deferred", "spam"] {
            *totals.entry(k.to_string()).or_insert(0) += get(k);
        }
        days.push(row);
    }
    let (delivered, failed) = (
        totals.get("delivered").copied().unwrap_or(0),
        totals.get("failed").copied().unwrap_or(0),
    );
    let rate = if delivered + failed > 0 {
        json!(round1(delivered as f64 * 100.0 / (delivered + failed) as f64))
    } else {
        Value::Null
    };

    let (mailboxes, storage_bytes, storage_quota_bytes) = pg
        .query_one(
            "SELECT count(*)::bigint, coalesce(sum(m.quota_used_bytes), 0)::bigint,
                    coalesce(sum(m.quota_limit_mb), 0)::bigint * 1048576
             FROM mailboxes m JOIN domains d ON d.id = m.domain_id WHERE d.domain_name = $1",
            &[&domain],
        )
        .await
        .map(|r| {
            (
                r.get::<_, i64>(0),
                r.get::<_, i64>(1),
                r.get::<_, i64>(2),
            )
        })
        .unwrap_or((0, 0, 0));

    let reputation = pg
        .query_opt(
            "SELECT p.reputation_score::float8, p.is_blacklisted FROM domains d
             JOIN ip_pools p ON p.id = d.assigned_ip_id WHERE d.domain_name = $1",
            &[&domain],
        )
        .await
        .ok()
        .flatten()
        .map(|r| json!({ "score": round1(r.get::<_, f64>(0)), "blacklisted": r.get::<_, bool>(1) }));

    // Fall back to the server's own sending-IP reputation when the domain
    // has no dedicated pool assigned.
    let reputation = match reputation {
        Some(rep) => rep,
        None => {
            let ip = server_ip();
            pg.query_one(
                "SELECT reputation_score::float8, is_blacklisted FROM ip_pools WHERE host(ip_address) = $1",
                &[&ip],
            )
            .await
            .map(|r| json!({ "score": round1(r.get::<_, f64>(0)), "blacklisted": r.get::<_, bool>(1) }))
            .unwrap_or(Value::Null)
        }
    };

    json!({
        "domain": domain,
        "days": days,
        "totals": {
            "sent": totals.get("sent").copied().unwrap_or(0),
            "received": totals.get("received").copied().unwrap_or(0),
            "delivered": delivered,
            "failed": failed,
            "deferred": totals.get("deferred").copied().unwrap_or(0),
            "spam": totals.get("spam").copied().unwrap_or(0),
            "rate": rate
        },
        "mailboxes": mailboxes,
        "storageBytes": storage_bytes,
        "storageQuotaBytes": storage_quota_bytes,
        "reputation": reputation
    })
}

/// F-004: `GET /api/v1/stats/export?format=csv` — mailDaily + byDomain as CSV.
pub async fn stats_export(
    State(state): State<AppState>,
    req: Request,
) -> (StatusCode, Body) {
    // API-key auth (F-058/F-064) — inline check for Bearer token
    let headers = req.headers();
    let auth_header = headers.get(AUTHORIZATION).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer "));
    if let Some(token) = auth_header {
        let api_keys = state.api_keys.read().unwrap();
        match api_keys.get(token) {
            Some(key) if !key.scopes.is_empty() => {}
            Some(_) => return (StatusCode::FORBIDDEN, Body::from("API key has no scopes")),
            None => return (StatusCode::FORBIDDEN, Body::from("Invalid API key")),
        }
        // Count the call (F-064)
        let mut usage = state.api_usage.write().unwrap();
        let entry = usage.entry(token.to_string()).or_insert_with(|| crate::types::ApiUsage {
            key_id: token.to_string(),
            total_calls: 0,
            calls_today: 0,
            calls_this_month: 0,
            error_count: 0,
            rate_limit_hits: 0,
            avg_latency_ms: 0.0,
            last_call_at: None,
            top_endpoints: Vec::new(),
        });
        entry.total_calls += 1;
        entry.last_call_at = Some(chrono::Utc::now().to_rfc3339());
    }

    // Build CSV from the same stats the JSON endpoint serves.
    let stats = admin_stats(&state).await;
    let mut csv = String::new();
    csv.push_str("section,key1,key2,key3,key4,key5,key6\n");
    if let Some(days) = stats.get("history").and_then(|h| h.get("mailDaily")).and_then(|d| d.as_array()) {
        for d in days {
            csv.push_str(&format!(
                "mailDaily,{},{},{},{},{},{}\n",
                d.get("day").and_then(|v| v.as_str()).unwrap_or(""),
                d.get("queued").and_then(|v| v.as_i64()).unwrap_or(0),
                d.get("delivered").and_then(|v| v.as_i64()).unwrap_or(0),
                d.get("failed").and_then(|v| v.as_i64()).unwrap_or(0),
                d.get("deferred").and_then(|v| v.as_i64()).unwrap_or(0),
                d.get("spam").and_then(|v| v.as_i64()).unwrap_or(0),
            ));
        }
    }
    if let Some(domains) = stats.get("byDomain").and_then(|d| d.as_array()) {
        for d in domains {
            csv.push_str(&format!(
                "byDomain,{},{},{},{},,\n",
                d.get("domain").and_then(|v| v.as_str()).unwrap_or(""),
                d.get("mailboxes").and_then(|v| v.as_i64()).unwrap_or(0),
                d.get("usedBytes").and_then(|v| v.as_i64()).unwrap_or(0),
                d.get("quotaMb").and_then(|v| v.as_i64()).unwrap_or(0),
            ));
        }
    }
    (StatusCode::OK, Body::from(csv))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_hard_bounce_550_user_unknown() {
        let line = "status=bounced 550 user unknown";
        assert_eq!(parse_bounce_kind(line), Some("hard"));
    }

    #[test]
    fn test_hard_bounce_550_domain_not_found() {
        let line = "status=bounced 550 domain not found";
        assert_eq!(parse_bounce_kind(line), Some("hard"));
    }

    #[test]
    fn test_hard_bounce_dsn_5_1_1() {
        let line = "status=bounced dsn=5.1.1";
        assert_eq!(parse_bounce_kind(line), Some("hard"));
    }

    #[test]
    fn test_soft_bounce_450_try_later() {
        let line = "status=bounced 450 try later";
        assert_eq!(parse_bounce_kind(line), Some("soft"));
    }

    #[test]
    fn test_soft_bounce_452_over_quota() {
        let line = "status=bounced 452 over quota";
        assert_eq!(parse_bounce_kind(line), Some("soft"));
    }

    #[test]
    fn test_soft_bounce_421_too_many_connections() {
        let line = "status=bounced 421 too many connections";
        assert_eq!(parse_bounce_kind(line), Some("soft"));
    }

    #[test]
    fn test_policy_bounce_554_blacklisted() {
        let line = "status=bounced 554 blacklisted";
        assert_eq!(parse_bounce_kind(line), Some("policy"));
    }

    #[test]
    fn test_policy_bounce_550_blocked() {
        let line = "status=bounced 550 blocked by policy";
        assert_eq!(parse_bounce_kind(line), Some("policy"));
    }

    #[test]
    fn test_auto_reply_not_bounce() {
        let line = "status=bounced auto-reply vacation";
        assert_eq!(parse_bounce_kind(line), None);
    }

    #[test]
    fn test_auto_reply_not_bounce_ooo() {
        let line = "status=bounced out of office auto-reply";
        assert_eq!(parse_bounce_kind(line), None);
    }
    #[test]
    fn test_real_postfix_hard_bounce_550_5_1_1() {
        let line = "2027-01-01T20:55:04.369991+06:00 s postfix/smtp[1234]: 04B10C54C7: to=<gone@recipient.example>, relay=mx.recipient.example[192.0.2.1]:25, delay=0.77, delays=0.59/0.08/0.11/0, dsn=5.1.1, status=bounced (host mx.recipient.example[192.0.2.1] said: 550 5.1.1 <gone@recipient.example>: Recipient address rejected: User unknown in virtual mailbox table (in reply to RCPT TO command))";
        assert_eq!(parse_bounce_kind(line), Some("hard"));
    }

    #[test]
    fn test_real_postfix_hard_bounce_dsn_5_4_4_domain_not_found() {
        // The dominant live bounce shape: DNS host/domain not found.
        let line = "2026-12-27T00:20:03.787480+06:00 s postfix/smtp[1221223]: 04B10C54C7: to=<root@s.dev.com>, orig_to=<root>, relay=none, delay=0.77, delays=0.59/0.08/0.11/0, dsn=5.4.4, status=bounced (Host or domain name not found. Name service error for name=s.dev.com type=AAAA: Host not found)";
        assert_eq!(parse_bounce_kind(line), Some("hard"));
    }

    #[test]
    fn test_real_postfix_policy_bounce_dsn_5_7_1() {
        let line = "2027-01-01T20:55:04+06:00 s postfix/smtp[1234]: ABC123DEF4: to=<u@recipient.example>, relay=mx.recipient.example[192.0.2.1]:25, delay=1, delays=0/0/1/0, dsn=5.7.1, status=bounced (host mx.recipient.example said: 554 5.7.1 Service unavailable; Client host blocked using zen.spamhaus.org)";
        assert_eq!(parse_bounce_kind(line), Some("policy"));
    }

    #[test]
    fn test_real_postfix_soft_bounce_queue_expired_dsn_4_4_7() {
        let line = "2027-01-01T20:55:04+06:00 s postfix/smtp[1234]: ABC123DEF4: to=<u@recipient.example>, relay=none, delay=432000, delays=432000/0/0/0, dsn=4.4.7, status=bounced (delivery temporarily suspended: connect to mx.recipient.example[192.0.2.1]:25: Connection timed out)";
        assert_eq!(parse_bounce_kind(line), Some("soft"));
    }

    #[test]
    fn test_bounce_sender_is_qmgr_from_not_recipient() {
        let mut tracker = SenderDomainTracker::default();
        tracker.observe("2027-01-01T20:55:03+06:00 s postfix/qmgr[1221223]: 04B10C54C7: from=<alice@sender.example>, size=596, nrcpt=1 (queue active)");
        let bounce = "2027-01-01T20:55:04+06:00 s postfix/smtp[1234]: 04B10C54C7: to=<gone@recipient.example>, relay=mx.recipient.example[192.0.2.1]:25, delay=0.77, delays=0.59/0.08/0.11/0, dsn=5.1.1, status=bounced (host mx said: 550 5.1.1 User unknown)";
        assert_eq!(tracker.sender_domain(bounce).as_deref(), Some("sender.example"));
        // Unknown queue id: unattributed, never the recipient domain.
        let orphan = bounce.replace("04B10C54C7", "FFFFFFFFFF");
        assert_eq!(tracker.sender_domain(&orphan), None);
        // After `removed`, a recycled queue id must not inherit the sender.
        tracker.observe("2027-01-01T20:55:05+06:00 s postfix/qmgr[1221223]: 04B10C54C7: removed");
        assert_eq!(tracker.sender_domain(bounce), None);
    }

    #[test]
    fn test_null_sender_dsn_is_unattributed() {
        let mut tracker = SenderDomainTracker::default();
        tracker.observe("2027-01-01T20:55:03+06:00 s postfix/qmgr[1]: ABC123DEF4: from=<>, size=596, nrcpt=1 (queue active)");
        assert_eq!(
            extract_sender_domain_from_line("postfix/qmgr[1]: ABC123DEF4: from=<>, size=1"),
            None
        );
    }

    #[test]
    fn test_log_timestamp_iso_and_classic() {
        let iso = log_timestamp("2027-01-01T20:55:04.369991+06:00 s postfix/smtp[1]: X").unwrap();
        assert_eq!(iso.format("%Y-%m-%dT%H:%M:%SZ").to_string(), "2027-01-01T14:55:04Z");
        assert!(log_timestamp("Jan  1 20:55:01 s postfix/smtp[1]: X").is_some());
        assert!(log_timestamp("not a log line").is_none());
    }

    #[test]
    fn test_server_ip_env_overrides_default() {
        assert_eq!(resolve_server_ip(Some("203.0.113.10")), "203.0.113.10");
        assert_eq!(resolve_server_ip(Some(" 203.0.113.10 ")), "203.0.113.10");
    }

    #[test]
    fn test_server_ip_falls_back_to_default() {
        assert_eq!(resolve_server_ip(None), DEFAULT_SERVER_IP);
        assert_eq!(resolve_server_ip(Some("")), DEFAULT_SERVER_IP);
        assert_eq!(resolve_server_ip(Some("   ")), DEFAULT_SERVER_IP);
    }

}
