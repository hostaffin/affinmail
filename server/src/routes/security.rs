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

    Json(json!({
        "domain": domain,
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
        "note": "Publish the TXT record at your DNS provider; no DNS API is connected so this panel validates but cannot push records.",
    }))
}

/* ------------------------------------------------------------------ */
/* F-039 — DMARC aggregate reports (from Stalwart, live)               */
/* ------------------------------------------------------------------ */

/// GET /api/v1/security/dmarc-reports — DMARC aggregate reports Stalwart has
/// received (x:DmarcInternalReport). Empty store → honest empty list.
pub async fn dmarc_reports(State(_state): State<AppState>) -> impl IntoResponse {
    let mut reports = Vec::new();
    let mut live = true;
    if let Some(ids) = crate::stats::stalwart_jmap(json!([
        ["x:DmarcInternalReport/query", { "accountId": "admin", "calculateTotal": true }, "0"]
    ]))
    .await
    .and_then(|r| r.get("ids").and_then(|i| i.as_array()).cloned())
    {
        if !ids.is_empty() {
            if let Some(list) = crate::stats::stalwart_jmap(json!([
                ["x:DmarcInternalReport/get", { "accountId": "admin", "ids": ids }, "0"]
            ]))
            .await
            .and_then(|r| r.get("list").and_then(|l| l.as_array()).cloned())
            {
                for r in list {
                    reports.push(r);
                }
            }
        }
    } else {
        live = false;
    }
    Json(json!({
        "live": live,
        "reports": reports,
        "count": reports.len(),
        "note": if live {
            "Aggregate DMARC reports received by this server (Stalwart x:DmarcInternalReport)."
        } else {
            "Stalwart admin API unreachable — report store state unknown."
        }
    }))
}

/* ------------------------------------------------------------------ */
/* F-041/F-042 — MTA-STS + TLS-RPT                                     */
/* ------------------------------------------------------------------ */

/// GET /api/v1/security/mts-sts/{domain} — live policy + DNS status.
pub async fn mta_sts(Path(domain): Path<String>) -> impl IntoResponse {
    let domain = domain.trim_end_matches('.').to_lowercase();
    let policy = crate::stats::stalwart_jmap(json!([
        ["x:MtaSts/get", { "accountId": "admin", "ids": ["singleton"] }, "0"]
    ]))
    .await
    .and_then(|r| r.get("list").and_then(|l| l.get(0)).cloned());

    let txt = dns_query(&format!("_mta-sts.{}", domain), "TXT").await;
    Json(json!({
        "domain": domain,
        "stalwartPolicy": policy,
        "dnsTxtHost": format!("_mta-sts.{}", domain),
        "dnsTxt": txt,
        "dnsWellKnown": format!("https://mta-sts.{}/.well-known/mta-sts.txt", domain),
        "recordTemplate": format!("v=STSv1; id={}", chrono::Utc::now().format("%Y%m%d%H%M%S")),
        "note": "Policy served by Stalwart at the well-known URL; publish the _mta-sts TXT record at your DNS provider.",
    }))
}

/// GET /api/v1/security/tls-rpt/{domain} — TLS-RPT record + received reports.
pub async fn tls_rpt(Path(domain): Path<String>) -> impl IntoResponse {
    let domain = domain.trim_end_matches('.').to_lowercase();
    let txt = dns_query(&format!("_smtp._tls.{}", domain), "TXT").await;
    let reports = crate::stats::stalwart_jmap(json!([
        ["x:TlsInternalReport/query", { "accountId": "admin", "calculateTotal": true }, "0"]
    ]))
    .await
    .map(|r| r.get("total").cloned().unwrap_or(Value::Null));
    Json(json!({
        "domain": domain,
        "dnsTxtHost": format!("_smtp._tls.{}", domain),
        "dnsTxt": txt,
        "recordTemplate": format!("v=TLSRPTv1; rua=mailto:postmaster@{}", domain),
        "reportsReceived": reports.unwrap_or(Value::Null),
        "note": "Publish the TXT record; JSON TLS reports arrive at the rua address and are parsed by Stalwart (x:TlsInternalReport).",
    }))
}

/* ------------------------------------------------------------------ */
/* F-043 — ARC                                                         */
/* ------------------------------------------------------------------ */

/// GET /api/v1/security/arc — live ARC settings from Stalwart (x:MtaStageData).
pub async fn arc_settings(State(_state): State<AppState>) -> impl IntoResponse {
    let settings = crate::stats::stalwart_jmap(json!([
        ["x:MtaStageData/get", { "accountId": "admin", "ids": ["singleton"] }, "0"]
    ]))
    .await;
    match settings {
        Some(s) => Json(json!({
            "live": true,
            "settings": s,
            "note": "ARC seal/sign configuration lives in Stalwart (x:MtaStageData); forwarded mail is sealed per these settings.",
        })),
        None => Json(json!({
            "live": false,
            "note": "Stalwart admin API unreachable — ARC settings unknown.",
        })),
    }
}

/* ------------------------------------------------------------------ */
/* F-044 — TLS certificate inventory                                   */
/* ------------------------------------------------------------------ */

/// GET /api/v1/security/certificates — cert inventory. Live: probe the local
/// mail listener for its cert; Stalwart's x:Certificate store for uploads.
pub async fn certificates(State(_state): State<AppState>) -> impl IntoResponse {
    let mut certs = Vec::new();

    // Real probe: read the served certificate off the SMTP submission listener.
    let probe = tokio::net::TcpStream::connect("127.0.0.1:465").await;
    if let Ok(stream) = probe {
        drop(stream);
        let out = tokio::process::Command::new("openssl")
            .args([
                "s_client",
                "-connect", "127.0.0.1:465",
                "-showcerts",
                "</dev/null",
            ])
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
            let dates: Vec<String> = text
                .lines()
                .filter(|l| l.contains("Not ") && l.contains(":"))
                .map(|l| l.trim().to_string())
                .collect();
            certs.push(json!({
                "listener": "smtps://0.0.0.0:465",
                "subject": subject,
                "issuer": issuer,
                "validity": dates,
                "source": "live-probe",
            }));
        }
    }

    // Uploaded certs in Stalwart's store.
    let stored = crate::stats::stalwart_jmap(json!([
        ["x:Certificate/query", { "accountId": "admin", "calculateTotal": true }, "0"]
    ]))
    .await
    .map(|r| r.get("total").cloned().unwrap_or(json!(0)));

    Json(json!({
        "certificates": certs,
        "stalwartCertificateCount": stored.unwrap_or(Value::Null),
        "provisioner": "manual",
        "note": "Let's Encrypt automation for mail hostnames is not configured on this instance (no ACME account); the live cert above is probed from the running listener. Upload custom PEMs through Stalwart's certificate store.",
    }))
}

/* ------------------------------------------------------------------ */
/* F-045 — Spam & antivirus configuration                              */
/* ------------------------------------------------------------------ */

/// GET /api/v1/security/spam — live spam config (thresholds, DNSBLs, rules).
pub async fn spam_settings(State(_state): State<AppState>) -> impl IntoResponse {
    let settings = crate::stats::stalwart_jmap(json!([
        ["x:SpamSettings/get", { "accountId": "admin", "ids": ["singleton"] }, "0"]
    ]))
    .await;
    let dnsbls = crate::stats::stalwart_jmap(json!([
        ["x:SpamDnsblServer/query", { "accountId": "admin", "calculateTotal": true }, "0"]
    ]))
    .await
    .map(|r| r.get("total").cloned().unwrap_or(json!(0)));
    let rules = crate::stats::stalwart_jmap(json!([
        ["x:SpamRule/query", { "accountId": "admin", "calculateTotal": true }, "0"]
    ]))
    .await
    .map(|r| r.get("total").cloned().unwrap_or(json!(0)));

    Json(json!({
        "live": settings.is_some(),
        "settings": settings,
        "dnsblCount": dnsbls.unwrap_or(Value::Null),
        "ruleCount": rules.unwrap_or(Value::Null),
        "quarantine": "Spam messages land in each recipient's Junk folder natively (Stalwart). The /quarantine endpoint lists, moves (to INBOX), and deletes Junk messages via IMAP — there is no separate quarantine store.",
        "note": "Live configuration from Stalwart (x:SpamSettings). Bayes training data is not present on this instance.",
    }))
}

/* ------------------------------------------------------------------ */
/* F-046 — Brute-force protection                                      */
/* ------------------------------------------------------------------ */

/// GET /api/v1/security/bruteforce — live ban rates + blocked IP list.
pub async fn bruteforce(State(_state): State<AppState>) -> impl IntoResponse {
    let security = crate::stats::stalwart_jmap(json!([
        ["x:Security/get", { "accountId": "admin", "ids": ["singleton"] }, "0"]
    ]))
    .await
    .and_then(|r| r.get("list").and_then(|l| l.get(0)).cloned());

    let blocked = crate::stats::stalwart_jmap(json!([
        ["x:BlockedIp/query", { "accountId": "admin", "calculateTotal": true }, "0"]
    ]))
    .await
    .map(|r| r.get("total").cloned().unwrap_or(json!(0)));

    let allowed = crate::stats::stalwart_jmap(json!([
        ["x:AllowedIp/query", { "accountId": "admin", "calculateTotal": true }, "0"]
    ]))
    .await
    .map(|r| r.get("total").cloned().unwrap_or(json!(0)));

    Json(json!({
        "live": security.is_some(),
        "settings": security,
        "blockedIps": blocked.unwrap_or(Value::Null),
        "whitelistedIps": allowed.unwrap_or(Value::Null),
        "note": "Ban thresholds are Stalwart's (x:Security.authBanRate etc.). Progressive escalation and geo-restriction are not configured on this instance.",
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
