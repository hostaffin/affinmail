//! Module D — Email Authentication & Security (F-035..F-046).
//!
//! DKIM truth is the live Rspamd signing key: selector `affin`, key file
//! `/var/lib/rspamd/dkim/<domain>.affin.key` (see routes::domain, whose
//! `dkim_state_value`/`rotate_dkim_key` this module shares). The PostgreSQL
//! `domains.dkim_*` columns are only a mirror of that key. External checks
//! (DNS lookup via Google DoH) are real; when a service is unreachable the
//! API says so instead of fabricating data.

use crate::state::AppState;
use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::IntoResponse,
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};

fn err(status: StatusCode, code: u16, msg: impl Into<String>) -> (StatusCode, Json<Value>) {
    (status, Json(json!({ "error": { "code": code, "message": msg.into() } })))
}

/* ------------------------------------------------------------------ */
/* Live Stalwart data helpers                                          */
/* ------------------------------------------------------------------ */

/// Pub wrapper for admin.rs: resolve DNS records via DoH.
pub async fn dns_query_pub(name: &str, rtype: &str) -> Option<Vec<String>> {
    dns_query(name, rtype).await
}

/// Pub wrapper for admin.rs: the registered Stalwart domain object.
pub async fn stalwart_domain_pub(name: &str) -> Option<Value> {
    stalwart_domain(name).await
}

/// The registered Stalwart domain object (matched by name).
async fn stalwart_domain(name: &str) -> Option<Value> {
    let ids = crate::stats::stalwart_jmap(json!([
        ["x:Domain/query", { "accountId": "admin" }, "0"]
    ]))
    .await?
    .get("ids")?
    .as_array()?
    .clone();
    if ids.is_empty() {
        return None;
    }
    let list = crate::stats::stalwart_jmap(json!([
        ["x:Domain/get", { "accountId": "admin", "ids": ids }, "0"]
    ]))
    .await?
    .get("list")?
    .as_array()?
    .clone();
    list.into_iter()
        .find(|d| d.get("name").and_then(|n| n.as_str()) == Some(name))
}

/// Resolve a DNS record via Google DoH (real network lookup).
async fn dns_query(name: &str, rtype: &str) -> Option<Vec<String>> {
    let url = format!(
        "https://dns.google/resolve?name={}&type={}",
        urlencode(name),
        rtype
    );
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(6))
        .build()
        .ok()?;
    let v: Value = client.get(&url).send().await.ok()?.json().await.ok()?;
    let answers = v.get("Answer")?.as_array()?;
    Some(
        answers
            .iter()
            .filter_map(|a| a.get("data").and_then(|d| d.as_str()).map(|s| s.to_string()))
            .collect(),
    )
}

fn urlencode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}


/* ------------------------------------------------------------------ */
/* Live Rspamd / fail2ban helpers (real stack: Postfix+Dovecot+Rspamd) */
/* ------------------------------------------------------------------ */

/// Rspamd controller /stat (127.0.0.1:11334 by default). Read-only stats
/// need no password on a default install; RSPAMD_CONTROLLER_PASSWORD is
/// sent when configured. None = controller genuinely unreachable.
async fn rspamd_stat() -> Option<Value> {
    let base = std::env::var("RSPAMD_CONTROLLER_URL")
        .unwrap_or_else(|_| "http://127.0.0.1:11334".to_string());
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(3))
        .build()
        .ok()?;
    let mut req = client.get(format!("{}/stat", base.trim_end_matches('/')));
    if let Ok(pw) = std::env::var("RSPAMD_CONTROLLER_PASSWORD") {
        if !pw.is_empty() { req = req.header("Password", pw); }
    }
    req.send().await.ok()?.json().await.ok()
}


/// SpamAssassin (spamd) live check: TCP connect to 127.0.0.1:783.
/// Role split: Rspamd = DKIM/ARC/rate-limit, SpamAssassin = content
/// scoring -> Junk quarantine via Dovecot Sieve.
async fn spamassassin_status() -> Value {
    let running = tokio::time::timeout(
        std::time::Duration::from_secs(2),
        tokio::net::TcpStream::connect("127.0.0.1:783"),
    ).await.map(|r| r.is_ok()).unwrap_or(false);
    json!({
        "engine": "spamassassin",
        "installed": std::path::Path::new("/usr/bin/spamassassin").exists(),
        "running": running,
        "endpoint": "127.0.0.1:783",
        "role": "content scoring -> Junk quarantine (Dovecot Sieve)",
        "requiredScore": 5.0,
    })
}
/// Count configured DNSBL checks (`rbl = "..."`) in the Rspamd rbl module
/// config plus any local override.
fn count_dnsbl_checks() -> usize {
    ["/etc/rspamd/modules.d/rbl.conf", "/etc/rspamd/local.d/rbl.conf"]
        .iter()
        .filter_map(|f| std::fs::read_to_string(f).ok())
        .map(|c| c.matches("rbl =").count() + c.matches("rbl=").count())
        .sum()
}

/// Number of Rspamd rule modules installed (modules.d/*.conf).
fn count_rspamd_modules() -> usize {
    std::fs::read_dir("/etc/rspamd/modules.d")
        .map(|d| d.flatten().filter(|e| e.path().extension().map(|x| x == "conf").unwrap_or(false)).count())
        .unwrap_or(0)
}

/// Enabled fail2ban jails parsed from jail.local + jail.d/*.conf|*.local.
fn fail2ban_enabled_jails() -> Vec<String> {
    let mut files: Vec<std::path::PathBuf> = vec![std::path::PathBuf::from("/etc/fail2ban/jail.local")];
    if let Ok(d) = std::fs::read_dir("/etc/fail2ban/jail.d") {
        let mut v: Vec<_> = d.flatten().map(|e| e.path()).collect();
        v.sort();
        files.extend(v);
    }
    let mut jails = Vec::new();
    for f in files {
        let Ok(content) = std::fs::read_to_string(&f) else { continue };
        let mut section = String::new();
        for line in content.lines() {
            let line = line.trim();
            if line.starts_with('[') && line.ends_with(']') {
                section = line[1..line.len() - 1].to_string();
            } else if !section.is_empty() && section != "DEFAULT" {
                let lower = line.to_lowercase().replace(' ', "");
                if lower == "enabled=true" && !jails.contains(&section) {
                    jails.push(section.clone());
                }
            }
        }
    }
    jails
}

fn is_internal_domain(domain: &str) -> bool {
    !domain.contains('.')
        || [".local", ".internal", ".test", ".invalid", ".example", ".home", ".lan"]
            .iter()
            .any(|s| domain.ends_with(s))
}

/* ------------------------------------------------------------------ */
/* F-035/F-036 — DKIM keys (Rspamd, selector `affin`)                  */
/* ------------------------------------------------------------------ */

/// Map one domain's shared DKIM state (routes::domain::dkim_state_value,
/// derived from the live Rspamd key file) onto the Server Admin row shape.
/// A domain with no installed key is reported unsigned with empty key
/// fields — never with a placeholder or another domain's key.
fn dkim_key_row(state: &Value) -> Value {
    let domain = state.get("domain").and_then(|v| v.as_str()).unwrap_or("");
    let selector = state
        .get("selector")
        .and_then(|v| v.as_str())
        .unwrap_or(crate::routes::domain::DKIM_LIVE_SELECTOR);
    let enabled = state.get("enabled").and_then(|v| v.as_bool()).unwrap_or(false);
    let verification = state
        .get("verification")
        .and_then(|v| v.as_str())
        .unwrap_or("unknown");
    json!({
        "id": Value::Null,
        "domain": domain,
        "selector": selector,
        "algorithm": "rsa",
        "stage": if enabled { "active" } else { "unsigned" },
        "createdAt": Value::Null,
        "enabled": enabled,
        "publicKey": state.get("public_key").and_then(|v| v.as_str()).unwrap_or(""),
        "dnsHost": state.get("dns_host").and_then(|v| v.as_str())
            .map(|h| h.to_string())
            .unwrap_or_else(|| format!("{}._domainkey.{}", selector, domain)),
        "dnsRecord": state.get("dns_record").and_then(|v| v.as_str()).unwrap_or(""),
        "dnsStatus": match verification {
            "verified" => "published",
            "missing" | "unsigned" => "missing",
            "mismatch" => "mismatch",
            _ => "unknown",
        },
        "verification": verification,
        "verificationDetail": state.get("verification_detail").cloned().unwrap_or(Value::Null),
        "source": "rspamd",
    })
}

/// Every known domain name: `mail_domains` plus any legacy `domains` mirror
/// rows, deduplicated. When the DB is not configured (or unreachable) the
/// in-memory domain list is used and the reason is returned alongside, so
/// callers can tell "no such domain" apart from "could not check".
async fn all_domain_names(state: &AppState) -> (Vec<String>, Option<String>) {
    let mut names = std::collections::BTreeSet::new();
    let mut unavailable: Option<String> = None;
    if crate::provision_db::database_configured() {
        match crate::provision_db::connect_db().await {
            Ok(client) => {
                match crate::provision_db::list_domains(&client).await {
                    Ok(rows) => names.extend(rows.into_iter().map(|r| r.domain)),
                    Err(e) => unavailable = Some(format!("domain list unavailable: {e}")),
                }
                if let Ok(rows) = client
                    .query("SELECT domain_name FROM domains", &[])
                    .await
                {
                    names.extend(rows.iter().map(|r| r.get::<_, String>(0)));
                }
            }
            Err(e) => unavailable = Some(format!("domain list unavailable: {e}")),
        }
    }
    if names.is_empty() && (!crate::provision_db::database_configured() || unavailable.is_some()) {
        let domains = state.domains.read().unwrap();
        names.extend(domains.values().map(|d| d.domain_name.clone()));
    }
    (
        names.into_iter().map(|d| d.to_lowercase()).collect(),
        unavailable,
    )
}

/// GET /api/v1/security/dkim — live DKIM state for every domain, read from
/// each domain's Rspamd `affin` key file (the key Rspamd actually signs
/// with) plus real DNS publication status via DoH.
pub async fn dkim_overview(State(state): State<AppState>) -> impl IntoResponse {
    let (domains, unavailable) = all_domain_names(&state).await;

    // Per-domain state includes a DNS lookup; run them concurrently so the
    // overview does not serialise one resolver round-trip per domain.
    let mut handles = Vec::new();
    for domain in &domains {
        let domain = domain.clone();
        handles.push(tokio::spawn(async move {
            crate::routes::domain::dkim_state_value(&domain).await
        }));
    }
    let mut keys = Vec::new();
    for handle in handles {
        if let Ok(state) = handle.await {
            keys.push(dkim_key_row(&state));
        }
    }

    // PostgreSQL `domains.dkim_*` mirrors the installed keypair per domain
    // (selector = the dated selector of the last rotation; the live signing
    // selector is always `affin`). Placeholder rows are flagged, never
    // presented as live. Private keys are never selected here.
    let mirror_note;
    let mut mirror: Vec<Value> = Vec::new();
    if let Some(pg) = crate::stats::pg_connect().await {
        match pg
            .query(
                "SELECT domain_name, dkim_selector, dkim_public_key FROM domains WHERE is_active = true OR is_active IS NULL",
                &[],
            )
            .await
        {
            Ok(rows) => {
                for r in rows {
                    let public_key: String = r.try_get(2).unwrap_or_default();
                    let placeholder =
                        crate::provision_db::dkim_key_is_placeholder(&public_key);
                    mirror.push(json!({
                        "domain": r.get::<_, String>(0),
                        "selector": r.try_get::<_, String>(1).unwrap_or_default(),
                        "publicKeyPreview": public_key.chars().take(40).collect::<String>(),
                        "placeholder": placeholder,
                    }));
                }
                mirror_note = "Stored DKIM keys mirrored in PostgreSQL domains.dkim_*; the live signing selector is affin and the key file is the source of truth. Placeholder rows must be regenerated by rotating the domain's DKIM key.".to_string();
            }
            Err(e) => mirror_note = format!("PostgreSQL mirror unavailable: {e}"),
        }
    } else {
        mirror_note = "PostgreSQL unavailable".to_string();
    }

    let key_store_ok = std::path::Path::new("/var/lib/rspamd/dkim").is_dir();
    Json(json!({
        "source": "rspamd",
        "rspamdReachable": key_store_ok,
        "selector": crate::routes::domain::DKIM_LIVE_SELECTOR,
        "keys": keys,
        "pgMirror": { "rows": mirror, "note": mirror_note },
        "note": if !key_store_ok {
            "Rspamd DKIM key store (/var/lib/rspamd/dkim) is not present on this server — domains shown unsigned are not being signed.".to_string()
        } else if let Some(reason) = unavailable {
            format!("Keys are read from the live Rspamd affin key files. {reason}; the domain list may be incomplete.")
        } else {
            "Keys are read from the live Rspamd affin key files — the exact keys outbound mail is signed with. Publish each DNS record shown; rotating a domain installs a fresh key immediately, so update its TXT record right after rotation.".to_string()
        }
    }))
}

/// POST /api/v1/security/dkim/rotate — install a fresh DKIM key for one
/// domain on the live Rspamd path (shared with Workspace Admin rotate):
/// new keypair, atomic replace of /var/lib/rspamd/dkim/<domain>.affin.key,
/// and a `domains` DB mirror via provision_db::upsert_domain_dkim.
#[derive(Deserialize)]
pub struct RotateBody {
    pub domain: String,
    pub algorithm: Option<String>, // rsa only; the affin signer is RSA
}

pub async fn dkim_rotate(
    State(state): State<AppState>,
    Json(body): Json<RotateBody>,
) -> Result<impl IntoResponse, (StatusCode, Json<Value>)> {
    let domain = body.domain.trim().trim_end_matches('.').to_lowercase();
    if !crate::routes::valid_domain_name(&domain) {
        return Err(err(
            StatusCode::BAD_REQUEST,
            400,
            format!("'{}' is not a valid domain name", domain),
        ));
    }
    if let Some(algo) = body.algorithm.as_deref() {
        if !algo.eq_ignore_ascii_case("rsa") {
            return Err(err(
                StatusCode::BAD_REQUEST,
                400,
                format!("Unsupported DKIM algorithm '{algo}': the Rspamd affin signer uses RSA"),
            ));
        }
    }
    let (domains, unavailable) = all_domain_names(&state).await;
    if !domains.iter().any(|d| d == &domain) {
        return Err(match unavailable {
            Some(reason) => err(StatusCode::SERVICE_UNAVAILABLE, 503, reason),
            None => err(
                StatusCode::NOT_FOUND,
                404,
                format!("Domain '{}' not found", domain),
            ),
        });
    }

    let mut body = crate::routes::domain::rotate_dkim_key(&domain)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, 500, e))?;
    // Server Admin row-shape aliases alongside the shared state fields.
    body["algorithm"] = json!("rsa");
    body["source"] = json!("rspamd");
    body["publicKey"] = body["public_key"].clone();
    body["dnsHost"] = body["dns_host"].clone();
    body["dnsRecord"] = body["dns_record"].clone();
    body["next"] = json!("Publish the new TXT record at your DNS provider now — outbound mail is already signed with the new key, and verification turns verified once the record propagates.");
    Ok(Json(body))
}

/* ------------------------------------------------------------------ */
/* F-038 — DMARC policy manager                                        */
/* ------------------------------------------------------------------ */

/// GET /api/v1/security/dmarc/{domain} — DMARC record check + recommended
/// record text. Reads live DNS, never invents a result.
pub async fn dmarc_get(Path(domain): Path<String>) -> impl IntoResponse {
    let domain = domain.trim_end_matches('.').to_lowercase();
    let host = format!("_dmarc.{}", domain);
    let lookup = dns_query(&host, "TXT").await;
    let record = lookup
        .as_ref()
        .and_then(|recs| recs.iter().find(|r| r.contains("v=DMARC1")).cloned());
    let policy = record
        .as_deref()
        .and_then(|r| r.split(';').find(|p| p.trim().starts_with("p=")))
        .map(|p| p.trim()[2..].to_string());
    let rua = record
        .as_deref()
        .and_then(|r| r.split(';').find(|p| p.trim().starts_with("rua=")))
        .map(|p| p.trim()[4..].to_string());

    let suggested = json!({
        "host": host,
        "type": "TXT",
        "value": format!("v=DMARC1; p={}; rua=mailto:postmaster@{}", policy.as_deref().unwrap_or("none"), domain),
    });

    let internal = is_internal_domain(&domain);
    Json(json!({
        "domain": domain,
        "internalDomain": internal,
        "record": record,
        "dnsHost": host,
        "policy": policy,
        "rua": rua,
        "found": record.is_some(),
        "dnsReachable": lookup.is_some(),
        "wizard": {
            "none": format!("v=DMARC1; p=none; rua=mailto:postmaster@{}", domain),
            "quarantine": format!("v=DMARC1; p=quarantine; pct=25; rua=mailto:postmaster@{}", domain),
            "reject": format!("v=DMARC1; p=reject; rua=mailto:postmaster@{}", domain),
        },
        "suggested": suggested,
        "note": if internal {
            "Internal/test domain — it has no public DNS zone, so a DMARC record cannot be published for it. DMARC applies once a real public domain is used."
        } else {
            "Publish the TXT record at your DNS provider; no DNS API is connected so this panel validates but cannot push records."
        },
    }))
}

/* ------------------------------------------------------------------ */
/* F-039 — DMARC aggregate reports (collection state)               */
/* ------------------------------------------------------------------ */

/// GET /api/v1/security/dmarc-reports — aggregate-report collection state.
/// Rspamd's dmarc module checks inbound mail, but report *collection*
/// (rua mailbox parsing) is not configured on this stack, so the honest
/// result is an empty list with the reason — never a fabricated store.
pub async fn dmarc_reports(State(_state): State<AppState>) -> impl IntoResponse {
    let reporting_configured = std::fs::read_to_string("/etc/rspamd/local.d/dmarc.conf")
        .map(|c| c.contains("reporting") && c.contains("enabled = true"))
        .unwrap_or(false);
    Json(json!({
        "live": true,
        "configured": reporting_configured,
        "reports": [],
        "count": 0,
        "note": if reporting_configured {
            "DMARC reporting is enabled in Rspamd; parsed aggregate reports are not stored by this panel yet."
        } else {
            "DMARC aggregate-report collection is not configured (no rua reporting in Rspamd local.d/dmarc.conf), so no reports are stored. Inbound DMARC checking by Rspamd is separate and active."
        }
    }))
}

/* ------------------------------------------------------------------ */
/* F-041/F-042 — MTA-STS + TLS-RPT                                     */
/* ------------------------------------------------------------------ */

/// GET /api/v1/security/mts-sts/{domain} — live DNS status. Policy-file
/// hosting (mta-sts.<domain>/.well-known) is not set up on this stack.
pub async fn mta_sts(Path(domain): Path<String>) -> impl IntoResponse {
    let domain = domain.trim_end_matches('.').to_lowercase();
    let txt = dns_query(&format!("_mta-sts.{}", domain), "TXT").await;
    Json(json!({
        "domain": domain,
        "policyHosted": false,
        "dnsTxtHost": format!("_mta-sts.{}", domain),
        "dnsTxt": txt,
        "dnsWellKnown": format!("https://mta-sts.{}/.well-known/mta-sts.txt", domain),
        "recordTemplate": format!("v=STSv1; id={}", chrono::Utc::now().format("%Y%m%d%H%M%S")),
        "note": "MTA-STS policy hosting is not configured on this server yet; the TXT template is shown for when the policy file is hosted. Publish the _mta-sts TXT record only after the well-known policy URL serves the policy.",
    }))
}

/// GET /api/v1/security/tls-rpt/{domain} — TLS-RPT DNS record status.
/// Report collection is not configured, so reportsReceived stays null.
pub async fn tls_rpt(Path(domain): Path<String>) -> impl IntoResponse {
    let domain = domain.trim_end_matches('.').to_lowercase();
    let txt = dns_query(&format!("_smtp._tls.{}", domain), "TXT").await;
    Json(json!({
        "domain": domain,
        "dnsTxtHost": format!("_smtp._tls.{}", domain),
        "dnsTxt": txt,
        "recordTemplate": format!("v=TLSRPTv1; rua=mailto:postmaster@{}", domain),
        "reportsReceived": Value::Null,
        "note": "TLS-RPT report collection is not configured on this server, so received-report counts are unknown (not zero). Publish the TXT record once a rua mailbox is monitored.",
    }))
}

/* ------------------------------------------------------------------ */
/* F-043 — ARC                                                         */
/* ------------------------------------------------------------------ */

/// GET /api/v1/security/arc — ARC state from the real Rspamd config.
/// ARC *verification* runs in Rspamd; ARC *signing* needs a key configured
/// in local.d/arc.conf, which is checked honestly here.
pub async fn arc_settings(State(_state): State<AppState>) -> impl IntoResponse {
    let local = std::fs::read_to_string("/etc/rspamd/local.d/arc.conf").unwrap_or_default();
    let signing = local.contains("path") || local.contains("use_redis = true") || local.contains("use_redis=true");
    let stat = rspamd_stat().await;
    Json(json!({
        "live": stat.is_some(),
        "configured": signing,
        "settings": {
            "engine": "rspamd",
            "verification": "active (Rspamd arc module)",
            "signingConfigured": signing,
            "selector": "arc",
        },
        "note": if signing {
            "ARC signing is on (selector arc) and forwarded mail is ARC-sealed. Receivers can only verify the seal once the arc._domainkey TXT record is published in the domain's public DNS; internal .local domains have no public DNS, so their seals cannot be verified externally yet."
        } else {
            "ARC verification is active, but ARC signing is not configured yet, so forwarded mail is not ARC-sealed."
        },
    }))
}

/* ------------------------------------------------------------------ */
/* F-044 — TLS certificate inventory                                   */
/* ------------------------------------------------------------------ */

/// GET /api/v1/security/certificates — cert inventory. Live: probe the local
/// mail listener for the certificate it actually serves.
pub async fn certificates(State(_state): State<AppState>) -> impl IntoResponse {
    let mut certs = Vec::new();

    // Real probe: read the served certificate off the SMTP submission listener.
    let probe = tokio::net::TcpStream::connect("127.0.0.1:465").await;
    if let Ok(stream) = probe {
        drop(stream);
        let out = tokio::process::Command::new("openssl")
            .args(["s_client", "-connect", "127.0.0.1:465", "-showcerts"])
            .stdin(std::process::Stdio::null())
            .output()
            .await;
        if let Ok(o) = out {
            let text = String::from_utf8_lossy(&o.stdout);
            let subject = text
                .lines()
                .find(|l| l.contains("subject="))
                .map(|l| l.trim().trim_start_matches("subject=").to_string());
            let issuer = text
                .lines()
                .find(|l| l.contains("issuer="))
                .map(|l| l.trim().trim_start_matches("issuer=").to_string());
            let mut dates: Vec<String> = Vec::new();
            if let (Some(a), Some(b)) = (text.find("-----BEGIN CERTIFICATE-----"), text.find("-----END CERTIFICATE-----")) {
                let pem = &text[a..b + "-----END CERTIFICATE-----".len()];
                let mut child = tokio::process::Command::new("openssl")
                    .args(["x509", "-noout", "-dates"])
                    .stdin(std::process::Stdio::piped())
                    .stdout(std::process::Stdio::piped())
                    .spawn();
                if let Ok(c) = &mut child {
                    use tokio::io::AsyncWriteExt;
                    if let Some(mut stdin) = c.stdin.take() {
                        let _ = stdin.write_all(pem.as_bytes()).await;
                    }
                }
                if let Ok(c) = child {
                    if let Ok(o) = c.wait_with_output().await {
                        dates = String::from_utf8_lossy(&o.stdout).lines().map(|l| l.trim().to_string()).collect();
                    }
                }
            }
            certs.push(json!({
                "listener": "smtps://0.0.0.0:465",
                "subject": subject,
                "issuer": issuer,
                "validity": dates,
                "source": "live-probe",
            }));
        }
    }

    Json(json!({
        "certificates": certs.clone(),
        "certificateCount": certs.len(),
        "provisioner": "manual",
        "note": "The live mail-listener certificate above is probed from the running service. Web panels are served by Caddy (automatic HTTPS); the mail hostname certificate is managed manually on this instance.",
    }))
}

/* ------------------------------------------------------------------ */
/* F-045 — Spam & antivirus configuration                              */
/* ------------------------------------------------------------------ */

/// GET /api/v1/security/spam — live Rspamd controller stats + DNSBL/module
/// counts from the real config. Unreachable only if the controller is down.
pub async fn spam_settings(State(_state): State<AppState>) -> impl IntoResponse {
    let stat = rspamd_stat().await;
    let spamassassin = spamassassin_status().await;
    let settings = stat.as_ref().map(|st| json!({
        "engine": "rspamd",
        "version": st.get("version"),
        "uptimeSeconds": st.get("uptime"),
        "scanned": st.get("scanned"),
        "spamCount": st.get("spam_count"),
        "hamCount": st.get("ham_count"),
        "learned": st.get("learned"),
        "actions": st.get("actions"),
    }));
    Json(json!({
        "live": stat.is_some(),
        "settings": settings,
        "scanned": stat.as_ref().and_then(|st| st.get("scanned").cloned()).unwrap_or(Value::Null),
        "spamCount": stat.as_ref().and_then(|st| st.get("spam_count").cloned()).unwrap_or(Value::Null),
        "rejected": stat.as_ref().and_then(|st| st.pointer("/actions/reject").cloned()).unwrap_or(Value::Null),
        "dnsblCount": count_dnsbl_checks(),
        "spamassassin": spamassassin,
        "ruleCount": count_rspamd_modules(),
        "quarantine": "Spam handling is by Rspamd score actions (reject / add header / greylist); messages delivered to a recipient's Junk folder can be listed, moved to INBOX, and deleted from the quarantine view via IMAP — there is no separate quarantine store.",
        "note": if stat.is_some() {
            "Live from the Rspamd controller (/stat on 127.0.0.1:11334). DNSBL checks and rule modules are counted from the installed Rspamd config."
        } else {
            "Rspamd controller (127.0.0.1:11334) did not answer — spam stats unknown. Check the rspamd service."
        },
    }))
}

/* ------------------------------------------------------------------ */
/* F-046 — Brute-force protection                                      */
/* ------------------------------------------------------------------ */

/// GET /api/v1/security/bruteforce — fail2ban state from its real config.
/// The ban database is root-only, so the current blocked-IP count is
/// honestly null (unknown) instead of a fabricated zero; enabled jails
/// and whether any mail jail exists are read from jail.d/jail.local.
pub async fn bruteforce(State(_state): State<AppState>) -> impl IntoResponse {
    let jails = fail2ban_enabled_jails();
    let mail_jail = jails.iter().any(|j| {
        let j = j.to_lowercase();
        j.contains("dovecot") || j.contains("postfix") || j.contains("sasl") || j.contains("mail")
    });
    let socket = std::path::Path::new("/var/run/fail2ban/fail2ban.sock").exists();
    Json(json!({
        "live": socket,
        "settings": {
            "engine": "fail2ban",
            "enabledJails": jails,
            "mailJailConfigured": mail_jail,
        },
        "blockedIps": Value::Null,
        "whitelistedIps": Value::Null,
        "note": if !socket {
            "fail2ban socket not found — brute-force protection may not be running.".to_string()
        } else if mail_jail {
            "fail2ban is running with a mail jail enabled. Current blocked-IP count is not readable by the panel (ban database is root-only), so it is shown as unknown.".to_string()
        } else {
            format!("fail2ban is running (jails: {}), but NO mail jail (dovecot/postfix) is enabled — mail login brute-force is not banned yet. Blocked-IP count is not readable by the panel (root-only ban database).", jails.join(", "))
        },
    }))
}

#[cfg(test)]
mod dkim_row_tests {
    use super::*;

    #[test]
    fn signed_domain_maps_to_published_row() {
        let state = json!({
            "domain": "example.com",
            "selector": "affin",
            "enabled": true,
            "dns_host": "affin._domainkey.example.com",
            "dns_record": "v=DKIM1; k=rsa; p=ABC",
            "public_key": "ABC",
            "verification": "verified",
            "verification_detail": "Published TXT matches the signing key.",
        });
        let row = dkim_key_row(&state);
        assert_eq!(row["domain"], "example.com");
        assert_eq!(row["selector"], "affin");
        assert_eq!(row["algorithm"], "rsa");
        assert_eq!(row["stage"], "active");
        assert_eq!(row["publicKey"], "ABC");
        assert_eq!(row["dnsHost"], "affin._domainkey.example.com");
        assert_eq!(row["dnsRecord"], "v=DKIM1; k=rsa; p=ABC");
        assert_eq!(row["dnsStatus"], "published");
        assert_eq!(row["source"], "rspamd");
    }

    #[test]
    fn unsigned_domain_is_honest_not_placeholder() {
        let state = json!({
            "domain": "example.org",
            "selector": "affin",
            "enabled": false,
            "dns_host": Value::Null,
            "dns_record": Value::Null,
            "public_key": Value::Null,
            "verification": "unsigned",
            "verification_detail": "No signing key is installed for this domain yet.",
        });
        let row = dkim_key_row(&state);
        assert_eq!(row["stage"], "unsigned");
        assert_eq!(row["enabled"], false);
        assert_eq!(row["publicKey"], "");
        assert_eq!(row["dnsRecord"], "");
        assert_eq!(row["dnsHost"], "affin._domainkey.example.org");
        assert_eq!(row["dnsStatus"], "missing");
    }

    #[test]
    fn internal_domains_detected() {
        assert!(is_internal_domain("affinmail.local"));
        assert!(is_internal_domain("demo.local"));
        assert!(!is_internal_domain("example.com"));
    }

    #[test]
    fn verification_states_map_to_dns_status() {
        for (verification, expected) in [
            ("verified", "published"),
            ("missing", "missing"),
            ("mismatch", "mismatch"),
            ("unknown", "unknown"),
        ] {
            let state = json!({
                "domain": "example.net",
                "selector": "affin",
                "enabled": true,
                "dns_host": "affin._domainkey.example.net",
                "dns_record": "v=DKIM1; k=rsa; p=XYZ",
                "public_key": "XYZ",
                "verification": verification,
                "verification_detail": "",
            });
            assert_eq!(dkim_key_row(&state)["dnsStatus"], expected, "{verification}");
        }
    }
}
