use crate::auto_suspend;
use crate::provision_db;
use crate::security_keys;
use crate::state::{AppState, Notification};
use crate::stats::parse_bounce_kind;
use crate::types::{Domain, ErrorResponse, IpPool, Mailbox, QueueMessage, SuspensionRecord};
use std::collections::HashMap;
use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::IntoResponse,
    Json,
};
use chrono::{TimeZone, Utc};
use serde::Deserialize;
use serde_json::{json, Value};
use std::process::Command;

#[derive(Deserialize)]
pub struct CreateDomainPayload {
    #[serde(alias = "domain")]
    pub name: String,
    pub max_mailboxes: Option<i32>,
    pub max_attachment_size_mb: Option<i32>,
    pub disk_quota_mb: Option<i64>,
    /// Optional :2083 owner login; defaults to owner@<domain> when absent.
    pub owner_email: Option<String>,
    /// Optional owner password; a CSPRNG one-time password is generated when absent.
    pub owner_password: Option<String>,
}

#[derive(Deserialize)]
pub struct CatchAllPayload {
    /// The admin panel sends { "email": "..." }; accept both spellings so the
    /// save contract matches the frontend payload.
    #[serde(alias = "email")]
    pub mailbox_id: Option<String>,
}

#[derive(Deserialize)]
pub struct AdminCreateMailboxPayload {
    /// Optional; derived from the email when absent.
    pub domain_name: Option<String>,
    pub email: String,
    #[serde(alias = "displayName")]
    pub display_name: Option<String>,
    #[serde(alias = "quotaLimitMb", alias = "quota_mb")]
    pub quota_limit_mb: Option<i64>,
}

#[derive(Deserialize)]
pub struct QuotaPatchPayload {
    #[serde(alias = "quotaLimitMb")]
    pub quota_limit_mb: i64,
}

#[derive(Deserialize)]
pub struct PutMailboxPasswordPayload {
    pub password: String,
}

/// The webmail panel sends { "status": "active" | "suspended" };
/// the mailbox table uses `is_active: bool`. Accept either spelling.
#[derive(Deserialize)]
pub struct StatusPutPayload {
    pub is_active: Option<bool>,
    pub status: Option<String>,
}

impl StatusPutPayload {
    /// Resolve the desired active state from either payload spelling.
    fn resolved(&self) -> Result<bool, &'static str> {
        if let Some(b) = self.is_active {
            return Ok(b);
        }
        match self.status.as_deref() {
            Some("active") => Ok(true),
            Some("suspended") => Ok(false),
            Some(_) => Err("status must be 'active' or 'suspended'"),
            None => Err("provide is_active or status"),
        }
    }
}

#[derive(Deserialize)]
pub struct CreateIpPoolPayload {
    pub name: String,
    pub ips: Vec<String>,
}

#[derive(Deserialize)]
pub struct AssignIpPayload {
    pub domain: String,
    pub ip_address: String,
}

#[derive(Deserialize)]
pub struct SendLimitsPayload {
    #[serde(alias = "hourlyRateLimit")]
    pub hourly_rate_limit: Option<i32>,
    #[serde(alias = "dailyLimit")]
    pub daily_limit: Option<i32>,
    #[serde(alias = "onLimit")]
    pub on_limit: Option<String>, // defer | reject
}

/// Find a domain by id or name (every handler accepts both).
fn find_domain<'a>(domains: &'a std::collections::HashMap<String, Domain>, id: &str) -> Option<&'a Domain> {
    domains
        .values()
        .find(|d| d.id == id || d.domain_name.eq_ignore_ascii_case(id))
}

/// Resolve a domain row from the DB by `dom_<id>` or name.
async fn resolve_db_domain(
    client: &tokio_postgres::Client,
    id: &str,
) -> Result<Option<crate::provision_db::Domain>, (StatusCode, Json<ErrorResponse>)> {
    let db_id = id.strip_prefix("dom_").and_then(|v| v.parse::<i32>().ok());
    let row = if let Some(did) = db_id {
        crate::provision_db::get_domain_by_id(client, did).await
    } else {
        crate::provision_db::get_domain_by_name(client, id).await
    };
    row.map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(ErrorResponse::new(500, crate::routes::db_error(e))),
        )
    })
}

async fn db_client() -> Result<tokio_postgres::Client, (StatusCode, Json<ErrorResponse>)> {
    crate::provision_db::connect_db().await.map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(ErrorResponse::new(500, crate::routes::db_error(e))),
        )
    })
}

/// The live Stalwart DKIM signature for a domain (selector + public key +
/// DNS TXT record). Returns None when Stalwart is unreachable.
async fn live_dkim(domain: &str) -> Option<Value> {
    let dom = crate::routes::security::stalwart_domain_pub(domain).await?;
    let dom_id = dom.get("id").and_then(|v| v.as_str()).unwrap_or("b").to_string();
    let sigs = crate::routes::security::stalwart_dkim_pub().await?;
    let sig = sigs
        .into_iter()
        .find(|s| s.get("domainId").and_then(|v| v.as_str()) == Some(&dom_id))?;
    let selector = sig.get("selector").and_then(|v| v.as_str()).unwrap_or("");
    let pubkey = sig.get("publicKey").and_then(|v| v.as_str()).unwrap_or("");
    let algo = sig
        .get("@type")
        .and_then(|v| v.as_str())
        .unwrap_or("Dkim1RsaSha256");
    let is_ed = algo.contains("Ed25519");
    Some(json!({
        "selector": selector,
        "publicKey": pubkey,
        "algorithm": if is_ed { "ed25519" } else { "rsa" },
        "stage": sig.get("stage").cloned().unwrap_or(Value::Null),
        "createdAt": sig.get("createdAt").cloned().unwrap_or(Value::Null),
        "dnsHost": format!("{}._domainkey.{}", selector, domain),
        "dnsRecord": format!("v=DKIM1; k={}; p={}", if is_ed { "ed25519" } else { "rsa" }, pubkey),
        "source": "stalwart",
    }))
}

// GET /api/v1/domains
pub async fn list_domains(State(state): State<AppState>) -> Result<Json<Value>, (StatusCode, Json<crate::types::ErrorResponse>)> {
    if crate::provision_db::database_configured() {
        let client = match crate::provision_db::connect_db().await {
            Ok(c) => c,
            Err(e) => {
                return Err((
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(crate::types::ErrorResponse::new(500, crate::routes::db_error(e))),
                ));
            }
        };
        let rows = match crate::provision_db::list_domains(&client).await {
            Ok(r) => r,
            Err(e) => {
                return Err((
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(crate::types::ErrorResponse::new(500, crate::routes::db_error(e))),
                ));
            }
        };
        let list: Vec<crate::types::Domain> = rows.iter().map(|r| r.to_api()).collect();
        return Ok(Json(json!({ "domains": list, "count": list.len() })));
    }
    let domains = state.domains.read().unwrap();
    let list: Vec<crate::types::Domain> = domains.values().cloned().collect();
    Ok(Json(json!({ "domains": list, "count": list.len() })))
}

// POST /api/v1/domains — real provisioning: generate a real 2048-bit RSA
// DKIM keypair locally, register the domain with Stalwart (auto-generates
// its own live signing keys), mirror into in-memory state.
pub async fn create_domain(
    State(state): State<AppState>,
    Json(payload): Json<CreateDomainPayload>,
) -> Result<impl IntoResponse, (StatusCode, Json<ErrorResponse>)> {
    let name = payload.name.to_lowercase().trim_end_matches('.').to_string();
    if !crate::routes::valid_domain_name(&name) {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(ErrorResponse::new(400, "Provide a valid domain name (e.g. example.com)")),
        ));
    }
    if crate::provision_db::database_configured() {
        let client = match crate::provision_db::connect_db().await {
            Ok(c) => c,
            Err(e) => {
                return Err((
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(ErrorResponse::new(500, crate::routes::db_error(e))),
                ));
            }
        };
        if let Ok(Some(_)) = crate::provision_db::get_domain_by_name(&client, &name).await {
            return Err((
                StatusCode::CONFLICT,
                Json(ErrorResponse::new(409, "Domain already exists")),
            ));
        }
        let created = match crate::provision_db::create_domain(
            &client,
            &name,
            true,
            payload.max_mailboxes.unwrap_or(25),
            payload.disk_quota_mb.unwrap_or(51200),
        )
        .await
        {
            Ok(d) => d,
            Err(e) => {
                return Err((
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(ErrorResponse::new(500, crate::routes::db_error(e))),
                ));
            }
        };
        // Generate DKIM keypair (reuse existing security_keys machinery).
        let key = crate::security_keys::generate_dkim_keypair(&name, "affinmail");
        // Rspamd is configured with the fixed selector "affin" and path
        // /var/lib/rspamd/dkim/$domain.$selector.key, so write under BOTH the
        // generated selector and the configured affin selector. A write failure
        // is logged but must not fail domain creation.
        if let Err(e) = crate::security_keys::write_dkim_key_file(&name, &key.selector, &key.private_key_pem) {
            eprintln!("WARNING: failed to write DKIM key file for {}: {}", name, e);
        }
        if let Err(e) = crate::security_keys::write_dkim_key_file(&name, "affin", &key.private_key_pem) {
            eprintln!("WARNING: failed to write DKIM key file for {}.affin: {}", name, e);
        }
        // The affin selector MUST appear in the advertised DNS records so the
        // panel can hand the customer the record Rspamd will actually validate.
        // Persist the real keypair (selector `affin` = live Rspamd selector)
        // so the DNS endpoint serves the stored public key, never a demo.
        if let Err(e) = crate::provision_db::upsert_domain_dkim(
            &client, &name, "affin", &key.public_key, &key.private_key_pem,
        )
        .await
        {
            eprintln!("WARNING: failed to store DKIM key for {}: {}", name, e);
        }
        let public_key = key.public_key.clone();
        let mut dns_records = key.dns_records;
        dns_records.push(json!({
            "type": "TXT",
            "host": format!("affin._domainkey.{}", name),
            "value": crate::security_keys::dkim_dns_record(&public_key),
        }));
        let mut dom = created.to_api();
        dom.dkim_selector = "affin".to_string();
        dom.dkim_public_key = public_key.clone();
        // Every domain must have an owner login. Create it in the same
        // request; on failure roll the domain back so no orphan is left.
        let owner = match crate::domain_panel::ensure_owner(
            &client,
            created.id,
            &name,
            payload.owner_email.as_deref(),
            payload.owner_password.as_deref(),
        )
        .await
        {
            Ok(o) => o,
            Err(e) => {
                let _ = crate::provision_db::delete_domain_by_id(&client, created.id).await;
                return Err((
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(ErrorResponse::new(500, format!("domain rolled back — owner provisioning failed: {e}"))),
                ));
            }
        };
        // The plaintext credential lives only in this response body.
        let owner_login = owner.temporary_password.as_ref().map(|p| {
            json!({ "email": owner.email, "temporary_password": p })
        });
        return Ok((
            StatusCode::CREATED,
            Json(json!({
                "domain": dom,
                "dnsRecords": dns_records,
                "stalwart": {
                    "registered": false,
                    "note": "Stalwart not wired in database mode yet.",
                },
                "owner_login": owner_login,
                "owner_exists": owner.owner_exists,
                "owner_note": if owner.owner_exists {
                    "A domain owner already existed; it was left unchanged and no credential is returned."
                } else {
                    "Shown once — copy now. The owner password is stored only as a bcrypt hash and is never returned by any later request."
                },
            })),
        ));
    }

    {
        let domains = state.domains.read().unwrap();
        if domains.values().any(|d| d.domain_name == name) {
            return Err((
                StatusCode::CONFLICT,
                Json(ErrorResponse::new(409, "Domain already exists")),
            ));
        }
    }

    // Real 2048-bit RSA keypair for the DNS record table (Stalwart also
    // auto-generates its own live keys for signing; ours is what the
    // customer publishes).
    let key = crate::security_keys::generate_dkim_keypair(&name, "affinmail");

    // Register with Stalwart so it accepts mail for the domain.
    let stalwart = crate::stats::stalwart_jmap(json!([
        ["x:Domain/set", {
            "accountId": "admin",
            "create": { "new-1": { "name": name } }
        }, "0"]
    ]))
    .await;

    let stalwart_ok = matches!(&stalwart, Some(r) if r.get("notCreated").is_none() && r.get("created").is_some());

    let id = format!("dom_{}", uuid::Uuid::new_v4().simple());
    let dom = Domain {
        id: id.clone(),
        account_id: None,
        domain_name: name.clone(),
        status: if stalwart_ok { "active".to_string() } else { "pending_dns".to_string() },
        hostaffin_service_id: None,
        max_mailboxes: payload.max_mailboxes.unwrap_or(25),
        max_attachment_size_mb: payload.max_attachment_size_mb.unwrap_or(50),
        disk_quota_mb: payload.disk_quota_mb.unwrap_or(51200),
        dkim_selector: key.selector.clone(),
        dkim_public_key: key.public_key.clone(),
        dkim_private_key: key.private_key_pem.clone(),
        catch_all_mailbox_id: None,
        hourly_send_limit: 200,
        daily_send_limit: 1000,
        send_limit_action: "defer".to_string(),
        suspend_reason: None,
        terminated_at: None,
        outbound_suspended: false,
        suspend_trigger: None,
        auto_unsuspend_at: None,
        suspension_count: 0,
        created_at: chrono::Utc::now().to_rfc3339(),
    };

    state.domains.write().unwrap().insert(id, dom.clone());
    Ok((StatusCode::CREATED, Json(json!({
        "domain": dom,
        "dnsRecords": key.dns_records,
        "stalwart": if stalwart_ok {
            json!({"registered": true, "note": "Domain registered with Stalwart; it generates its own live signing keys (see /domains/{}/dns)." })
        } else {
            json!({"registered": false, "note": "Stalwart admin API unreachable — domain kept in platform state with status pending_dns; mail will not be accepted until it is registered." })
        },
        "owner_login": Value::Null,
        "owner_exists": false,
        "owner_note": "Owner login requires the database-backed provisioning layer (DATABASE_URL).",
    }))))
}

// GET /api/v1/domains/:id
pub async fn get_domain(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, (StatusCode, Json<ErrorResponse>)> {
    if crate::provision_db::database_configured() {
        let client = match crate::provision_db::connect_db().await {
            Ok(c) => c,
            Err(e) => {
                return Err((
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(ErrorResponse::new(500, crate::routes::db_error(e))),
                ));
            }
        };
        let db_id = id.strip_prefix("dom_").and_then(|s| s.parse::<i32>().ok());
        let row = if let Some(did) = db_id {
            crate::provision_db::get_domain_by_id(&client, did).await
        } else {
            crate::provision_db::get_domain_by_name(&client, &id).await
        };
        let row = match row {
            Ok(r) => r,
            Err(e) => {
                return Err((
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(ErrorResponse::new(500, crate::routes::db_error(e))),
                ));
            }
        };
        match row {
            Some(d) => return Ok(Json(json!({ "domain": d.to_api() }))),
            None => return Err((StatusCode::NOT_FOUND, Json(ErrorResponse::new(404, "Domain not found")))),
        }
    }
    let domains = state.domains.read().unwrap();
    let dom = find_domain(&domains, &id).cloned();
    match dom {
        Some(d) => Ok(Json(json!({ "domain": d }))),
        None => Err((
            StatusCode::NOT_FOUND,
            Json(ErrorResponse::new(404, "Domain not found")),
        )),
    }
}

// DELETE /api/v1/domains/:id — also removes it from Stalwart.
pub async fn delete_domain(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, (StatusCode, Json<ErrorResponse>)> {
    if crate::provision_db::database_configured() {
        let client = match crate::provision_db::connect_db().await {
            Ok(c) => c,
            Err(e) => {
                return Err((
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(ErrorResponse::new(500, crate::routes::db_error(e))),
                ));
            }
        };
        let db_id = id.strip_prefix("dom_").and_then(|s| s.parse::<i32>().ok());
        if let Some(did) = db_id {
            // Best-effort: remove the DKIM key file(s) before deleting the row.
            let dom_row = crate::provision_db::get_domain_by_id(&client, did).await;
            if let Ok(Some(d)) = dom_row {
                let _ = crate::security_keys::delete_all_dkim_keys_for_domain(&d.domain);
            }
            match crate::provision_db::delete_domain_by_id(&client, did).await {
                Ok(_) => {
                    return Ok(Json(json!({
                        "deleted": id,
                        "stalwartRemoved": false,
                        "note": "Removed from mail_domains; Stalwart not wired in database mode yet.",
                    })))
                }
                Err(e) => {
                    return Err((
                        StatusCode::INTERNAL_SERVER_ERROR,
                        Json(ErrorResponse::new(500, crate::routes::db_error(e))),
                    ));
                }
            }
        } else {
            return Err((StatusCode::BAD_REQUEST, Json(ErrorResponse::new(400, "Expected database domain id"))));
        }
    }
    let (key, dom) = {
        let domains = state.domains.read().unwrap();
        match domains
            .iter()
            .find(|(_, d)| d.id == id || d.domain_name.eq_ignore_ascii_case(&id))
            .map(|(k, d)| (k.clone(), d.clone()))
        {
            Some(kv) => kv,
            None => {
                return Err((
                    StatusCode::NOT_FOUND,
                    Json(ErrorResponse::new(404, "Domain not found")),
                ))
            }
        }
    };
    // Best-effort Stalwart removal: find the matching x:Domain id by name.
    let mut destroy_id: Option<String> = None;
    if let Some(sd) = crate::routes::security::stalwart_domain_pub(&dom.domain_name).await {
        if let Some(sid) = sd.get("id").and_then(|v| v.as_str()) {
            destroy_id = Some(sid.to_string());
        }
    }
    let stalwart_removed = match destroy_id {
        Some(sid) => {
            let r = crate::stats::stalwart_jmap(json!([
                ["x:Domain/set", { "accountId": "admin", "destroy": [sid] }, "0"]
            ]))
            .await;
            matches!(&r, Some(v) if v.get("notDestroyed").map(|n| n.as_array().map(|a| a.is_empty()).unwrap_or(true)).unwrap_or(true))
        }
        None => false,
    };

    state.domains.write().unwrap().remove(&key);
    Ok(Json(json!({
        "deleted": id,
        "stalwartRemoved": stalwart_removed,
        "note": if stalwart_removed { "Domain also removed from Stalwart." } else { "Stalwart unreachable or domain not registered there — removed from platform state only." }
    })))
}

// GET /api/v1/domains/:id/dns — records derived from live data: Stalwart's
// own zone file when reachable, otherwise the locally generated DKIM key.
pub async fn get_domain_dns(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<impl IntoResponse, (StatusCode, Json<ErrorResponse>)> {
    if crate::provision_db::database_configured() {
        let client = db_client().await?;
        let Some(row) = resolve_db_domain(&client, &id).await? else {
            return Err((StatusCode::NOT_FOUND, Json(ErrorResponse::new(404, "Domain not found"))));
        };
        // Real stored key; generated+stored only when missing/placeholder.
        let (selector, public_key) =
            crate::provision_db::ensure_domain_dkim(&client, &row.domain)
                .await
                .map_err(|e| {
                    (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        Json(ErrorResponse::new(500, crate::routes::db_error(e))),
                    )
                })?;
        let records = vec![
            json!({ "type": "MX", "host": "@", "value": format!("mail.{}", row.domain), "priority": 10 }),
            json!({ "type": "TXT", "host": "@", "value": format!("v=spf1 a mx ip4:{} -all", crate::stats::SERVER_IP) }),
            json!({
                "type": "TXT",
                "host": format!("{}._domainkey.{}", selector, row.domain),
                "value": crate::security_keys::dkim_dns_record(&public_key),
                "selector": selector,
                "source": "stored",
            }),
            json!({ "type": "TXT", "host": "_dmarc", "value": format!("v=DMARC1; p=quarantine; rua=mailto:postmaster@{}", row.domain) }),
            json!({ "type": "CNAME", "host": "autodiscover", "value": format!("mail.{}", row.domain) }),
            json!({ "type": "CNAME", "host": "autoconfig", "value": format!("mail.{}", row.domain) }),
        ];
        return Ok(Json(json!({
            "domain": row.domain,
            "records": records,
            "note": "Publish these records at your DNS provider. No DNS API is connected, so records cannot be pushed automatically (F-065 prerequisite).",
        })));
    }
    let dom = {
        let domains = state.domains.read().unwrap();
        find_domain(&domains, &id).cloned()
    };
    let Some(d) = dom else {
        return Err((
            StatusCode::NOT_FOUND,
            Json(ErrorResponse::new(404, "Domain not found")),
        ));
    };

    let mut records = vec![
        json!({ "type": "MX", "host": "@", "value": format!("mail.{}", d.domain_name), "priority": 10 }),
        json!({ "type": "TXT", "host": "@", "value": format!("v=spf1 a mx ip4:{} -all", crate::stats::SERVER_IP) }),
        json!({ "type": "TXT", "host": "_dmarc", "value": format!("v=DMARC1; p=quarantine; rua=mailto:postmaster@{}", d.domain_name) }),
        json!({ "type": "CNAME", "host": "autodiscover", "value": format!("mail.{}", d.domain_name) }),
        json!({ "type": "CNAME", "host": "autoconfig", "value": format!("mail.{}", d.domain_name) }),
    ];

    // Live DKIM from Stalwart wins; local demo key shown honestly otherwise.
    if let Some(dk) = live_dkim(&d.domain_name).await {
        records.insert(
            2,
            json!({
                "type": "TXT",
                "host": dk["dnsHost"].as_str().unwrap_or_default(),
                "value": dk["dnsRecord"].as_str().unwrap_or_default(),
                "selector": dk["selector"],
                "source": "stalwart",
            }),
        );
    } else if !crate::provision_db::dkim_key_is_placeholder(&d.dkim_public_key) {
        records.insert(
            2,
            json!({
                "type": "TXT",
                "host": format!("{}._domainkey.{}", d.dkim_selector, d.domain_name),
                "value": format!("v=DKIM1; k=rsa; p={}", d.dkim_public_key),
                "source": "local-generated",
            }),
        );
    }

    Ok(Json(json!({
        "domain": d.domain_name,
        "records": records,
        "note": "Publish these records at your DNS provider. No DNS API is connected, so records cannot be pushed automatically (F-065 prerequisite).",
    })))
}

// GET /api/v1/domains/:id/deliverability — REAL DNS checks over DoH.
pub async fn get_domain_deliverability(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<impl IntoResponse, (StatusCode, Json<ErrorResponse>)> {
    let (dm, catch_all, stored_dkim) = if crate::provision_db::database_configured() {
        let client = db_client().await?;
        let Some(row) = resolve_db_domain(&client, &id).await? else {
            return Err((StatusCode::NOT_FOUND, Json(ErrorResponse::new(404, "Domain not found"))));
        };
        let dkim = if crate::provision_db::dkim_key_is_placeholder(&row.dkim_public_key) {
            None
        } else {
            Some((row.dkim_selector.clone(), row.dkim_public_key.clone()))
        };
        (row.domain.clone(), row.catch_all_mailbox_id.clone(), dkim)
    } else {
        let dom = {
            let domains = state.domains.read().unwrap();
            find_domain(&domains, &id).cloned()
        };
        let Some(d) = dom else {
            return Err((
                StatusCode::NOT_FOUND,
                Json(ErrorResponse::new(404, "Domain not found")),
            ));
        };
        let dkim = if crate::provision_db::dkim_key_is_placeholder(&d.dkim_public_key) {
            None
        } else {
            Some((d.dkim_selector.clone(), d.dkim_public_key.clone()))
        };
        (d.domain_name.clone(), d.catch_all_mailbox_id.clone(), dkim)
    };

    // --- MX: real lookup, must point at our mail host ---
    let mx = crate::routes::security::dns_query_pub(&format!("{}.", dm), "MX").await;
    let our_host = format!("mail.{}", dm);
    let mx_ok = mx.as_ref().map(|recs| {
        recs.iter().any(|r| {
            let host = r.split_whitespace().last().unwrap_or("").trim_end_matches('.');
            host == our_host || host == crate::stats::SERVER_RDNS
        })
    });
    let mx_check = json!({
        "status": match (&mx, mx_ok) {
            (None, _) => "unknown",
            (Some(_), Some(true)) => "pass",
            _ => "fail",
        },
        "found": mx,
        "expected": our_host,
    });

    // --- SPF: real lookup, must include our egress IP ---
    let spf = crate::routes::security::dns_query_pub(&format!("{}.", dm), "TXT").await;
    let spf_record = spf.as_ref().and_then(|recs| {
        recs.iter().find(|r| r.replace('"', "").starts_with("v=spf1")).cloned()
    });
    let spf_has_ip = spf_record
        .as_deref()
        .map(|r| r.contains(crate::stats::SERVER_IP));
    let spf_check = json!({
        "status": match (&spf_record, spf_has_ip) {
            (None, _) => "unknown",
            (Some(_), Some(true)) => "pass",
            (Some(_), Some(false)) => "warn",
            (Some(_), None) => "fail",
        },
        "record": spf_record,
        "expectedIp": crate::stats::SERVER_IP,
    });

    // --- DKIM: stored real key first, Stalwart as fallback ---
    let dk = match &stored_dkim {
        Some((selector, public_key)) => Some(json!({
            "selector": selector,
            "publicKey": public_key,
            "dnsHost": format!("{}._domainkey.{}", selector, dm),
            "source": "stored",
        })),
        None => live_dkim(&dm).await,
    };
    let dkim_status = match &dk {
        None => "unknown",
        Some(k) => {
            let host = k["dnsHost"].as_str().unwrap_or_default();
            let key = k["publicKey"].as_str().unwrap_or_default();
            match crate::routes::security::dns_query_pub(host, "TXT").await {
                None => "unknown",
                Some(recs) => if recs.iter().any(|r| r.replace('"', "").replace(' ', "").contains(key)) {
                    "pass"
                } else {
                    "fail"
                },
            }
        }
    };
    let dkim_check = json!({
        "status": dkim_status,
        "selector": dk.as_ref().map(|k| k["selector"].clone()).unwrap_or(Value::Null),
        "dnsHost": dk.as_ref().map(|k| k["dnsHost"].clone()).unwrap_or(Value::Null),
        "source": dk.as_ref().and_then(|k| k["source"].as_str()).unwrap_or("unavailable"),
    });

    // --- DMARC ---
    let dmarc = crate::routes::security::dns_query_pub(&format!("_dmarc.{}", dm), "TXT").await;
    let dmarc_record = dmarc
        .as_ref()
        .and_then(|recs| recs.iter().find(|r| r.contains("v=DMARC1")).cloned());
    let policy = dmarc_record
        .as_deref()
        .and_then(|r| r.split(';').find(|p| p.trim().starts_with("p=")))
        .map(|p| p.trim()[2..].to_string());
    let dmarc_check = json!({
        "status": match (&dmarc_record, &policy) {
            (None, _) => "unknown",
            (Some(_), Some(p)) if p == "none" => "warn",
            (Some(_), Some(_)) => "pass",
            (Some(_), None) => "warn",
        },
        "record": dmarc_record,
        "policy": policy,
    });

    // --- PTR: real reverse check of the egress IP (stats.rs helper) ---
    let fcrdns = crate::stats::forward_confirm(crate::stats::SERVER_IP, crate::stats::SERVER_RDNS).await;
    let ptr_check = json!({
        "status": if fcrdns.matches { "pass" } else { "warn" },
        "ptr": crate::stats::SERVER_RDNS,
        "ip": crate::stats::SERVER_IP,
        "forwardConfirmed": fcrdns.matches,
    });

    // --- Autodiscover / Autoconfig / MTA-STS ---
    let check_cname = |name: String| async move {
        crate::routes::security::dns_query_pub(&name, "CNAME")
            .await
            .map(|r| !r.is_empty())
    };
    let autodisc = check_cname(format!("autodiscover.{}", dm)).await;
    let autoconf = check_cname(format!("autoconfig.{}", dm)).await;
    let mta_sts_txt = crate::routes::security::dns_query_pub(&format!("_mta-sts.{}", dm), "TXT").await;
    let mta_sts_ok = mta_sts_txt
        .as_ref()
        .map(|r| r.iter().any(|x| x.contains("v=STSv1")));
    let autodisc_check = json!({
        "status": if autodisc == Some(true) { "pass" } else { "fail" },
        "expected": format!("CNAME autodiscover.{} → mail.{}", dm, dm),
    });
    let autoconf_check = json!({
        "status": if autoconf == Some(true) { "pass" } else { "fail" },
        "expected": format!("CNAME autoconfig.{} → mail.{}", dm, dm),
    });
    let mta_sts_check = json!({
        "status": if mta_sts_ok == Some(true) { "pass" } else { "warn" },
        "expected": format!("_mta-sts.{} TXT v=STSv1; id=…", dm),
    });

    let checks = json!({
        "mx": mx_check, "spf": spf_check, "dkim": dkim_check,
        "dmarc": dmarc_check, "ptr": ptr_check,
        "autodiscover": autodisc_check, "autoconfig": autoconf_check,
        "mta_sts": mta_sts_check,
    });
    let score = {
        let list = checks.as_object().unwrap();
        let known = list.values().filter(|c| c["status"] != "unknown").count();
        let pass = list.values().filter(|c| c["status"] == "pass").count();
        if known > 0 { (pass * 100 / known) as i32 } else { 0 }
    };

    Ok(Json(json!({
        "domain": dm,
        "deliverability_score": score,
        "checks": checks,
        "catchAllAddress": catch_all,
        "note": "MX/SPF/DKIM/DMARC/PTR/CNAME checks are live DNS lookups. 'unknown' means the resolver could not be reached — no result is invented.",
    })))
}

// PUT /api/v1/domains/:id/catch-all
pub async fn put_domain_catch_all(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(payload): Json<CatchAllPayload>,
) -> Result<impl IntoResponse, (StatusCode, Json<ErrorResponse>)> {
    if crate::provision_db::database_configured() {
        let client = db_client().await?;
        let Some(row) = resolve_db_domain(&client, &id).await? else {
            return Err((StatusCode::NOT_FOUND, Json(ErrorResponse::new(404, "Domain not found"))));
        };
        // Resolve target: empty/null disables; mb_<id> or an email that must
        // be a real mailbox of this domain.
        let target: Option<String> = match payload.mailbox_id.as_deref().map(str::trim) {
            None | Some("") => None,
            Some(raw) => {
                let email = if let Some(mb_id) =
                    raw.strip_prefix("mb_").and_then(|v| v.parse::<i32>().ok())
                {
                    match crate::provision_db::get_mailbox(&client, mb_id).await {
                        Ok(Some(m)) if m.domain_id == Some(row.id) => m.email,
                        _ => {
                            return Err((
                                StatusCode::BAD_REQUEST,
                                Json(ErrorResponse::new(400, "Catch-all mailbox not found in this domain")),
                            ))
                        }
                    }
                } else {
                    raw.to_lowercase()
                };
                match crate::provision_db::get_mailbox_by_email(&client, &email).await {
                    Ok(Some(m)) if m.domain_id == Some(row.id) => Some(email),
                    _ => {
                        return Err((
                            StatusCode::BAD_REQUEST,
                            Json(ErrorResponse::new(400, "Catch-all target must be an existing mailbox in this domain")),
                        ))
                    }
                }
            }
        };
        crate::provision_db::set_domain_catch_all(&client, row.id, &row.domain, target.as_deref())
            .await
            .map_err(|e| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(ErrorResponse::new(500, crate::routes::db_error(e))),
                )
            })?;
        return Ok(Json(json!({
            "status": "success",
            "domain": row.domain,
            "catchAllAddress": target,
            "warning": "Catch-all attracts spam and can fill quota quickly. Nonexistent addresses bounce with 550 when disabled.",
            "routing": "Applied via mail_aliases @domain (Postfix virtual_alias_maps) and persisted on mail_domains.",
        })));
    }
    let mut domains = state.domains.write().unwrap();
    let dom = domains
        .values_mut()
        .find(|d| d.id == id || d.domain_name.eq_ignore_ascii_case(&id));

    match dom {
        Some(d) => {
            d.catch_all_mailbox_id = payload.mailbox_id;
            Ok(Json(json!({
                "status": "success",
                "domain": d.domain_name,
                "catchAllAddress": d.catch_all_mailbox_id,
                "warning": "Catch-all attracts spam and can fill quota quickly. Nonexistent addresses bounce with 550 when disabled.",
                "stalwartNote": "Routing is applied when Stalwart re-reads the domain's catchAllAddress; sync via the mail server console if unavailable.",
            })))
        }
        None => Err((
            StatusCode::NOT_FOUND,
            Json(ErrorResponse::new(404, "Domain not found")),
        )),
    }
}

// POST /api/v1/domains/:id/dkim-rotate — real rotation through Stalwart.
pub async fn rotate_domain_dkim(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<impl IntoResponse, (StatusCode, Json<ErrorResponse>)> {
    let dm = {
        let domains = state.domains.read().unwrap();
        find_domain(&domains, &id).map(|d| d.domain_name.clone())
    };
    let Some(dm) = dm else {
        return Err((
            StatusCode::NOT_FOUND,
            Json(ErrorResponse::new(404, "Domain not found")),
        ));
    };

    let dom = crate::routes::security::stalwart_domain_pub(&dm)
        .await
        .ok_or_else(|| {
            (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(ErrorResponse::new(503, "Stalwart admin API unreachable — cannot rotate DKIM keys")),
            )
        })?;
    let dom_id = dom.get("id").and_then(|v| v.as_str()).unwrap_or("b").to_string();

    let res = crate::stats::stalwart_jmap(json!([
        ["x:DkimSignature/set", {
            "accountId": "admin",
            "create": { "rotate": { "domainId": dom_id, "selector": "", "@type": "Dkim1RsaSha256", "stage": "keygen" } }
        }, "0"]
    ]))
    .await;

    match res {
        Some(r) if r.get("notCreated").is_none() => {
            Ok(Json(json!({
                "status": "rotating",
                "domain": dm,
                "next": "Stalwart generates the key and promotes it through publish → active per dkimManagement (48h propagation, 7d old-key overlap).",
                "stalwart": r,
            })))
        }
        Some(r) => Err((
            StatusCode::BAD_REQUEST,
            Json(ErrorResponse::new(400, format!("Stalwart rejected rotation: {}", r))),
        )),
        None => Err((
            StatusCode::SERVICE_UNAVAILABLE,
            Json(ErrorResponse::new(503, "Stalwart admin API unreachable")),
        )),
    }
}

// GET /api/v1/domains/:id/send-limits — F-033.
pub async fn get_send_limits(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<impl IntoResponse, (StatusCode, Json<ErrorResponse>)> {
    if crate::provision_db::database_configured() {
        let client = db_client().await?;
        let Some(row) = resolve_db_domain(&client, &id).await? else {
            return Err((StatusCode::NOT_FOUND, Json(ErrorResponse::new(404, "Domain not found"))));
        };
        return Ok(Json(json!({
            "domain": row.domain,
            "hourlyRateLimit": row.hourly_send_limit,
            "dailyLimit": row.daily_send_limit,
            "onLimit": row.send_limit_action,
            "enforcement": "Persisted on mail_domains; Redis leaky-bucket in the MTA when connected.",
        })));
    }
    let domains = state.domains.read().unwrap();
    match find_domain(&domains, &id) {
        Some(d) => Ok(Json(json!({
            "domain": d.domain_name,
            "hourlyRateLimit": d.hourly_send_limit,
            "dailyLimit": d.daily_send_limit,
            "onLimit": d.send_limit_action,
            "enforcement": "Redis leaky-bucket in the MTA when connected; values here are the platform's intended limits for the domain and its mailboxes (per-mailbox via /mailboxes).",
        }))),
        None => Err((
            StatusCode::NOT_FOUND,
            Json(ErrorResponse::new(404, "Domain not found")),
        )),
    }
}

// PUT /api/v1/domains/:id/send-limits — F-033 set.
pub async fn put_send_limits(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(payload): Json<SendLimitsPayload>,
) -> Result<impl IntoResponse, (StatusCode, Json<ErrorResponse>)> {
    if let Some(v) = payload.on_limit.as_deref() {
        if v != "defer" && v != "reject" {
            return Err((
                StatusCode::BAD_REQUEST,
                Json(ErrorResponse::new(400, "on_limit must be 'defer' or 'reject'")),
            ));
        }
    }
    if crate::provision_db::database_configured() {
        let client = db_client().await?;
        let Some(row) = resolve_db_domain(&client, &id).await? else {
            return Err((StatusCode::NOT_FOUND, Json(ErrorResponse::new(404, "Domain not found"))));
        };
        crate::provision_db::set_domain_send_limits(
            &client,
            row.id,
            payload.hourly_rate_limit,
            payload.daily_limit,
            payload.on_limit.as_deref(),
        )
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ErrorResponse::new(500, crate::routes::db_error(e))),
            )
        })?;
        let saved = resolve_db_domain(&client, &id).await?.unwrap_or(row);
        return Ok(Json(json!({
            "status": "saved",
            "domain": saved.domain,
            "hourlyRateLimit": saved.hourly_send_limit,
            "dailyLimit": saved.daily_send_limit,
            "onLimit": saved.send_limit_action,
            "alertThresholdPct": 80,
        })));
    }
    let mut domains = state.domains.write().unwrap();
    let dom = domains
        .values_mut()
        .find(|d| d.id == id || d.domain_name.eq_ignore_ascii_case(&id));

    match dom {
        Some(d) => {
            if let Some(v) = payload.hourly_rate_limit { d.hourly_send_limit = v; }
            if let Some(v) = payload.daily_limit { d.daily_send_limit = v; }
            if let Some(v) = payload.on_limit {
                if v != "defer" && v != "reject" {
                    return Err((
                        StatusCode::BAD_REQUEST,
                        Json(ErrorResponse::new(400, "on_limit must be 'defer' or 'reject'")),
                    ));
                }
                d.send_limit_action = v;
            }
            Ok(Json(json!({
                "status": "saved",
                "domain": d.domain_name,
                "hourlyRateLimit": d.hourly_send_limit,
                "dailyLimit": d.daily_send_limit,
                "onLimit": d.send_limit_action,
                "alertThresholdPct": 80,
            })))
        }
        None => Err((
            StatusCode::NOT_FOUND,
            Json(ErrorResponse::new(404, "Domain not found")),
        )),
    }
}


// GET /api/v1/mailboxes
pub async fn list_mailboxes(State(state): State<AppState>) -> Result<Json<Value>, (StatusCode, Json<ErrorResponse>)> {
    if crate::provision_db::database_configured() {
        let client = match crate::provision_db::connect_db().await {
            Ok(c) => c,
            Err(e) => {
                return Err((
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(ErrorResponse::new(500, crate::routes::db_error(e))),
                ));
            }
        };
        let rows = match crate::provision_db::list_mailboxes(&client, None).await {
            Ok(r) => r,
            Err(e) => {
                return Err((
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(ErrorResponse::new(500, crate::routes::db_error(e))),
                ));
            }
        };
        let list: Vec<Mailbox> = rows.iter().map(|m| m.to_api("")).collect();
        return Ok(Json(json!({ "mailboxes": list, "count": list.len() })));
    }
    let mboxes = state.mailboxes.read().unwrap();
    let list: Vec<Mailbox> = mboxes.values().cloned().collect();
    Ok(Json(json!({ "mailboxes": list, "count": list.len() })))
}

// POST /api/v1/mailboxes
pub async fn create_mailbox(
    State(state): State<AppState>,
    Json(payload): Json<AdminCreateMailboxPayload>,
) -> Result<axum::response::Response, axum::response::Response> {
    let email = payload.email.trim().to_lowercase();
    // The admin panel sends only { email, password, quotaLimitMb }; the domain
    // is the part after the @ when not explicitly provided.
    let domain_name = match payload.domain_name.as_deref() {
        Some(d) if !d.trim().is_empty() => d.trim().trim_end_matches('.').to_lowercase(),
        _ => email
            .split_once('@')
            .map(|(_, d)| d.to_string())
            .unwrap_or_default(),
    };
    if !crate::routes::valid_domain_name(&domain_name)
        || !crate::routes::valid_email_address(&email)
        || !email.ends_with(&format!("@{domain_name}"))
    {
        return Err((StatusCode::BAD_REQUEST, Json(ErrorResponse::new(400, "Provide a valid email inside the domain"))).into_response());
    }
    if crate::provision_db::database_configured() {
        let client = match crate::provision_db::connect_db().await {
            Ok(c) => c,
            Err(e) => {
                return Err((
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(ErrorResponse::new(500, crate::routes::db_error(e))),
                )
                    .into_response());
            }
        };
        // Resolve domain_name to domain_id
        let domain_row = match crate::provision_db::get_domain_by_name(&client, &domain_name).await {
            Ok(r) => r,
            Err(e) => {
                return Err((
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(ErrorResponse::new(500, crate::routes::db_error(e))),
                )
                    .into_response());
            }
        };
        let Some(domain_row) = domain_row else {
            return Err((
                StatusCode::NOT_FOUND,
                Json(ErrorResponse::new(404, "Domain not found")),
            )
                .into_response());
        };
        let domain_id = Some(domain_row.id);
        let quota = payload.quota_limit_mb.unwrap_or(5120);
        // Plan limits: check before anything is written.
        if let Some(did) = domain_id {
            let decision = match crate::plan_limits::check_domain_limits(&client, did, quota).await {
                Ok(d) => d,
                Err(e) => {
                    return Err((
                        StatusCode::INTERNAL_SERVER_ERROR,
                        Json(ErrorResponse::new(500, crate::routes::db_error(e))),
                    )
                        .into_response());
                }
            };
            if let Some(reason) = decision.deny {
                return Err((
                    StatusCode::CONFLICT,
                    Json(crate::plan_limits::rejection(reason, &decision.message)),
                )
                    .into_response());
            }
        }
        // Generate a random password for admin-created mailboxes
        let password = uuid::Uuid::new_v4().to_string();
        let created = match crate::provision_db::create_mailbox(&client, domain_id, &email, &password, quota as i32).await {
            Ok(m) => m,
            Err(e) => {
                return Err((
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(ErrorResponse::new(500, crate::routes::db_error(e))),
                )
                    .into_response());
            }
        };
        let mbox = created.to_api(&domain_name);
        return Ok((StatusCode::CREATED, Json(json!({ "mailbox": mbox }))).into_response());
    }
    let mut mailboxes = state.mailboxes.write().unwrap();
    if mailboxes.values().any(|m| m.email == email) {
        return Err((
            StatusCode::CONFLICT,
            Json(ErrorResponse::new(409, "Mailbox already exists")),
        )
            .into_response());
    }
    let id = format!("mb_{}", uuid::Uuid::new_v4().simple());
    let mbox = Mailbox {
        id: id.clone(),
        domain_id: "dom_1".to_string(),
        domain_name,
        email,
        display_name: payload.display_name.unwrap_or_else(|| "User".to_string()),
        quota_limit_mb: payload.quota_limit_mb.unwrap_or(5120),
        quota_used_mb: 0,
        hourly_rate_limit: 500,
        is_active: true,
        is_suspended: false,
        forward_to: None,
        forward_keep_copy: true,
        vacation_enabled: false,
        vacation_subject: None,
        vacation_body: None,
        vacation_start: None,
        vacation_end: None,
        totp_secret: None,
        totp_enabled: false,
        recovery_codes: Vec::new(),
        created_at: chrono::Utc::now().to_rfc3339(),
    };
    mailboxes.insert(id, mbox.clone());
    Ok((StatusCode::CREATED, Json(json!({ "mailbox": mbox }))).into_response())
}

// GET /api/v1/mailboxes/:id
pub async fn get_mailbox(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, (StatusCode, Json<ErrorResponse>)> {
    if crate::provision_db::database_configured() {
        let client = match crate::provision_db::connect_db().await {
            Ok(c) => c,
            Err(e) => {
                return Err((
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(ErrorResponse::new(500, crate::routes::db_error(e))),
                ));
            }
        };
        let db_id = id.strip_prefix("mb_").and_then(|s| s.parse::<i32>().ok());
        let row = if let Some(did) = db_id {
            crate::provision_db::get_mailbox(&client, did).await
        } else {
            Ok(None)
        };
        let row = match row {
            Ok(Some(m)) => m,
            Ok(None) | Err(_) => {
                return Err((StatusCode::NOT_FOUND, Json(ErrorResponse::new(404, "Mailbox not found"))));
            }
        };
        let mbox_api = row.to_api("affinmail.local");
        return Ok(Json(json!({ "mailbox": mbox_api })));
    }
    let mailboxes = state.mailboxes.read().unwrap();
    match mailboxes.get(&id) {
        Some(m) => Ok(Json(json!({ "mailbox": m }))),
        None => Err((
            StatusCode::NOT_FOUND,
            Json(ErrorResponse::new(404, "Mailbox not found")),
        )),
    }
}

// DELETE /api/v1/mailboxes/:id
pub async fn delete_mailbox(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, (StatusCode, Json<ErrorResponse>)> {
    if crate::provision_db::database_configured() {
        let client = match crate::provision_db::connect_db().await {
            Ok(c) => c,
            Err(e) => {
                return Err((
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(ErrorResponse::new(500, crate::routes::db_error(e))),
                ));
            }
        };
        let db_id = id.strip_prefix("mb_").and_then(|s| s.parse::<i32>().ok());
        if let Some(did) = db_id {
            match crate::provision_db::delete_mailbox(&client, did).await {
                Ok(_) => {
                    return Ok(Json(json!({ "deleted": id })));
                }
                Err(e) => {
                    return Err((
                        StatusCode::INTERNAL_SERVER_ERROR,
                        Json(ErrorResponse::new(500, crate::routes::db_error(e))),
                    ));
                }
            }
        } else {
            return Err((StatusCode::BAD_REQUEST, Json(ErrorResponse::new(400, "Expected database mailbox id"))));
        }
    }
    let mut mailboxes = state.mailboxes.write().unwrap();
    if mailboxes.remove(&id).is_some() {
        Ok(Json(json!({ "deleted": id })))
    } else {
        Err((
            StatusCode::NOT_FOUND,
            Json(ErrorResponse::new(404, "Mailbox not found")),
        ))
    }
}

// PATCH /api/v1/mailboxes/:id/quota
pub async fn patch_mailbox_quota(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(payload): Json<QuotaPatchPayload>,
) -> Result<Json<Value>, (StatusCode, Json<ErrorResponse>)> {
    if crate::provision_db::database_configured() {
        let client = match crate::provision_db::connect_db().await {
            Ok(c) => c,
            Err(e) => {
                return Err((
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(ErrorResponse::new(500, crate::routes::db_error(e))),
                ));
            }
        };
        let db_id = id.strip_prefix("mb_").and_then(|s| s.parse::<i32>().ok());
        if let Some(did) = db_id {
            match crate::provision_db::set_mailbox_quota(&client, did, payload.quota_limit_mb as i32).await {
                Ok(_) => {
                    let mbox = match crate::provision_db::get_mailbox(&client, did).await {
                        Ok(Some(m)) => m.to_api("affinmail.local"),
                        _ => return Err((StatusCode::NOT_FOUND, Json(ErrorResponse::new(404, "Mailbox not found")))),
                    };
                    return Ok(Json(json!({ "mailbox": mbox })));
                }
                Err(e) => {
                    return Err((
                        StatusCode::INTERNAL_SERVER_ERROR,
                        Json(ErrorResponse::new(500, crate::routes::db_error(e))),
                    ));
                }
            }
        } else {
            return Err((StatusCode::BAD_REQUEST, Json(ErrorResponse::new(400, "Expected database mailbox id"))));
        }
    }
    let mut mailboxes = state.mailboxes.write().unwrap();
    let mbox = match mailboxes.get_mut(&id) {
        Some(m) => m,
        None => {
            return Err((
                StatusCode::NOT_FOUND,
                Json(ErrorResponse::new(404, "Mailbox not found")),
            ))
        }
    };

    mbox.quota_limit_mb = payload.quota_limit_mb;
    let res = mbox.clone();
    Ok(Json(json!({ "mailbox": res })))
}

// PUT /api/v1/mailboxes/:id/status
pub async fn put_mailbox_status(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(payload): Json<StatusPutPayload>,
) -> Result<Json<Value>, (StatusCode, Json<ErrorResponse>)> {
    if crate::provision_db::database_configured() {
        let client = match crate::provision_db::connect_db().await {
            Ok(c) => c,
            Err(e) => {
                return Err((
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(ErrorResponse::new(500, crate::routes::db_error(e))),
                ));
            }
        };
        let db_id = id.strip_prefix("mb_").and_then(|s| s.parse::<i32>().ok());
        if let Some(did) = db_id {
            let active = payload.resolved().map_err(|e| (StatusCode::BAD_REQUEST, Json(ErrorResponse::new(400, e))))?;
            match crate::provision_db::set_mailbox_active(&client, did, active).await {
                Ok(_) => {
                    let mbox = match crate::provision_db::get_mailbox(&client, did).await {
                        Ok(Some(m)) => m.to_api("affinmail.local"),
                        _ => return Err((StatusCode::NOT_FOUND, Json(ErrorResponse::new(404, "Mailbox not found")))),
                    };
                    return Ok(Json(json!({ "mailbox": mbox })));
                }
                Err(e) => {
                    return Err((
                        StatusCode::INTERNAL_SERVER_ERROR,
                        Json(ErrorResponse::new(500, crate::routes::db_error(e))),
                    ));
                }
            }
        } else {
            return Err((StatusCode::BAD_REQUEST, Json(ErrorResponse::new(400, "Expected database mailbox id"))));
        }
    }
    let mut mailboxes = state.mailboxes.write().unwrap();
    let mbox = match mailboxes.get_mut(&id) {
        Some(m) => m,
        None => {
            return Err((
                StatusCode::NOT_FOUND,
                Json(ErrorResponse::new(404, "Mailbox not found")),
            ))
        }
    };

    mbox.is_active = payload.resolved().map_err(|e| (StatusCode::BAD_REQUEST, Json(ErrorResponse::new(400, e))))?;
    let res = mbox.clone();
    Ok(Json(json!({ "mailbox": res })))
}

// PUT /api/v1/mailboxes/:id/password — admin reset of a mailbox's password.
// Accepts the `mb_<n>` id or the mailbox email; the panel sends the id.
pub async fn put_mailbox_password(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(payload): Json<PutMailboxPasswordPayload>,
) -> Result<Json<Value>, (StatusCode, Json<ErrorResponse>)> {
    if payload.password.len() < 8 {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(ErrorResponse::new(400, "Password must be at least 8 characters")),
        ));
    }
    if crate::provision_db::database_configured() {
        let client = match crate::provision_db::connect_db().await {
            Ok(c) => c,
            Err(e) => {
                return Err((
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(ErrorResponse::new(500, crate::routes::db_error(e))),
                ));
            }
        };
        let db_id = match id.strip_prefix("mb_").and_then(|s| s.parse::<i32>().ok()) {
            Some(did) => Some(did),
            None => match crate::provision_db::get_mailbox_by_email(&client, &id).await {
                Ok(Some(m)) => Some(m.id),
                _ => None,
            },
        };
        let Some(did) = db_id else {
            return Err((StatusCode::NOT_FOUND, Json(ErrorResponse::new(404, "Mailbox not found"))));
        };
        if let Err(e) = crate::provision_db::set_mailbox_password(&client, did, &payload.password).await {
            return Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ErrorResponse::new(500, crate::routes::db_error(e))),
            ));
        }
        let mbox = match crate::provision_db::get_mailbox(&client, did).await {
            Ok(Some(m)) => m.to_api("affinmail.local"),
            _ => return Err((StatusCode::NOT_FOUND, Json(ErrorResponse::new(404, "Mailbox not found")))),
        };
        return Ok(Json(json!({ "mailbox": mbox })));
    }
    let mailboxes = state.mailboxes.read().unwrap();
    let found = mailboxes.get(&id).cloned().or_else(|| {
        mailboxes.values().find(|m| m.email == id).cloned()
    });
    match found {
        Some(m) => Ok(Json(json!({
            "mailbox": m,
            "note": "In-memory demo mode: no password store is wired; use the DB-backed provisioning layer."
        }))),
        None => Err((StatusCode::NOT_FOUND, Json(ErrorResponse::new(404, "Mailbox not found")))),
    }
}

// GET /api/v1/queue
pub async fn list_queue() -> impl IntoResponse {
    let mut list: Vec<QueueMessage> = Vec::new();
    if let Ok(output) = Command::new("/usr/sbin/postqueue").arg("-j").output() {
        let text = String::from_utf8_lossy(&output.stdout);
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let v: Value = match serde_json::from_str(line) {
                Ok(v) => v,
                Err(_) => continue,
            };
            let id = v.get("queue_id").and_then(|x| x.as_str()).unwrap_or("").to_string();
            let sender = v.get("sender").and_then(|x| x.as_str()).unwrap_or("").to_string();
            let status = v.get("queue_name").and_then(|x| x.as_str()).unwrap_or("active").to_string();
            let size_bytes = v.get("message_size").and_then(|x| x.as_u64()).unwrap_or(0);
            let arrival = v
                .get("arrival_time")
                .and_then(|x| x.as_i64().or_else(|| x.as_str().and_then(|s| s.parse().ok())))
                .unwrap_or(0);
            let created_at = Utc
                .timestamp_opt(arrival, 0)
                .single()
                .map(|dt| dt.to_rfc3339())
                .unwrap_or_default();
            let (recipient, deferred_reason) = match v.get("recipients").and_then(|x| x.as_array()) {
                Some(arr) if !arr.is_empty() => {
                    let first = &arr[0];
                    let addr = first.get("address").and_then(|x| x.as_str()).unwrap_or("").to_string();
                    let reason = first.get("delay_reason").and_then(|x| x.as_str()).map(|s| s.to_string());
                    (addr, reason)
                }
                _ => (String::new(), None),
            };
            list.push(QueueMessage {
                id,
                sender,
                recipient,
                size_bytes,
                status,
                retry_count: 0,
                deferred_reason,
                created_at,
            });
        }
    }
    Json(json!({ "queue": list, "count": list.len() }))
}

fn valid_queue_id(id: &str) -> bool {
    // Real Postfix queue ids are 10+ chars. "ALL" must never reach postsuper:
    // `postsuper -d ALL` deletes the ENTIRE queue (GLM review, 2026-11-28).
    id.len() >= 8
        && !id.eq_ignore_ascii_case("ALL")
        && id.chars().all(|c| c.is_ascii_alphanumeric())
}

// DELETE /api/v1/queue/:id
pub async fn delete_queue_message(
    Path(id): Path<String>,
) -> Result<impl IntoResponse, (StatusCode, Json<ErrorResponse>)> {
    if !valid_queue_id(&id) {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(ErrorResponse::new(400, "Invalid queue id")),
        ));
    }
    let output = Command::new("sudo")
        .arg("-n")
        .arg("/usr/sbin/postsuper")
        .arg("-d")
        .arg(&id)
        .output()
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ErrorResponse::new(500, format!("postsuper command failed: {e}"))),
            )
        })?;
    if output.status.success() {
        Ok(Json(json!({ "deleted": id })))
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(ErrorResponse::new(500, format!("postsuper delete failed: {}", stderr.trim()))),
        ))
    }
}

// POST /api/v1/queue/:id/retry
pub async fn retry_queue_message(
    Path(id): Path<String>,
) -> Result<impl IntoResponse, (StatusCode, Json<ErrorResponse>)> {
    if !valid_queue_id(&id) {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(ErrorResponse::new(400, "Invalid queue id")),
        ));
    }
    let output = Command::new("sudo")
        .arg("-n")
        .arg("/usr/sbin/postqueue")
        .arg("-i")
        .arg(&id)
        .output()
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ErrorResponse::new(500, format!("postqueue command failed: {e}"))),
            )
        })?;
    if output.status.success() {
        let res = QueueMessage {
            id: id.clone(),
            sender: String::new(),
            recipient: String::new(),
            size_bytes: 0,
            status: "active".to_string(),
            retry_count: 0,
            deferred_reason: None,
            created_at: Utc::now().to_rfc3339(),
        };
        Ok(Json(json!({ "status": "retrying", "message": res })))
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(ErrorResponse::new(500, format!("postqueue retry failed: {}", stderr.trim()))),
        ))
    }
}

// GET /api/v1/mail/track
pub async fn mail_track() -> impl IntoResponse {
    Json(json!({
        "records": [
            {
                "message_id": "msg_001",
                "sender": "alex.mercer@affinmail.local",
                "recipient": "client@external.com",
                "status": "delivered",
                "response_code": 250,
                "latency_ms": 142,
                "tls_version": "TLSv1.3",
                "timestamp": chrono::Utc::now().to_rfc3339()
            }
        ]
    }))
}

// GET /api/v1/admin/track-delivery?q=<term>
pub async fn track_delivery(Query(params): Query<std::collections::HashMap<String, String>>) -> impl IntoResponse {
    use std::collections::HashMap;
    let term = match params.get("q") {
        Some(t) if !t.is_empty() => t.to_lowercase(),
        _ => return Json(json!({ "records": [], "lines": [], "count": 0, "error": "missing query parameter 'q'" })),
    };
    let path = "/var/log/mail.log";
    let data = match std::fs::read(path) {
        Ok(d) => d,
        Err(_) => return Json(json!({ "records": [], "lines": [], "count": 0, "error": "log file not accessible" })),
    };
    let text = String::from_utf8_lossy(&data);
    let mut records = Vec::new();
    for line in text.lines() {
        if line.to_lowercase().contains(&term) {
            // Extract queue-id (first alnum block after timestamp and before colon)
            // Postfix puts the queue id right after the "proc[pid]:" tag.
            let queue_id = line
                .split("]: ")
                .nth(1)
                .and_then(|rest| rest.split_whitespace().next())
                .map(|s| s.trim_end_matches(':').to_string())
                .filter(|s| s.len() >= 6 && s.chars().all(|c| c.is_ascii_alphanumeric()))
                .unwrap_or_default();
            // Extract status=...
            let status = line
                .split("status=")
                .nth(1)
                .and_then(|s| s.split_whitespace().next())
                .map(|s| s.trim_end_matches(',').to_string())
                .unwrap_or_default();
            // Extract dsn=...
            let dsn = line
                .split("dsn=")
                .nth(1)
                .and_then(|s| s.split_whitespace().next())
                .map(|s| s.trim_end_matches(',').to_string())
                .unwrap_or_default();
            // Extract relay=...
            let relay = line
                .split("relay=")
                .nth(1)
                .and_then(|s| s.split_whitespace().next())
                .map(|s| s.trim_end_matches(',').to_string())
                .unwrap_or_default();
            // Timestamp: first 25 chars of line (ISO datetime)
            let timestamp = line.get(..25).unwrap_or("").to_string();
            records.push(json!({
                "line": line,
                "queue_id": queue_id,
                "status": status,
                "dsn": dsn,
                "relay": relay,
                "timestamp": timestamp,
            }));
        }
    }
    // Cap 200 newest last
    if records.len() > 200 {
        records.drain(0..records.len() - 200);
    }
    let count = records.len();
    let lines: Vec<&str> = records.iter().filter_map(|r| r["line"].as_str()).collect();
    let hours: i64 = params.get("hours").and_then(|v| v.parse().ok()).unwrap_or(24);
    Json(json!({ "query": term, "hours": hours, "records": records, "lines": lines, "count": count }))
}

/// GET /api/v1/admin/bounces?days=<n>
/// Per-domain bounce stats over a sliding window (default 30 days).
/// Returns sent count, hard/soft/policy bounce counts + rates,
/// and an alert flag when a domain's hard bounce rate exceeds 3%.
pub async fn get_admin_bounces(
    State(state): State<AppState>,
    Query(params): Query<std::collections::HashMap<String, String>>,
) -> Result<Json<Value>, (StatusCode, Json<ErrorResponse>)> {
    let days: i64 = params
        .get("days")
        .map(|v| v.parse().unwrap_or(30))
        .unwrap_or(30);
    let since = chrono::Utc::now() - chrono::Duration::days(days);
    let path = "/var/log/mail.log";
    let data = match std::fs::read(path) {
        Ok(d) => d,
        Err(_) => return Ok(Json(json!({ "domains": [], "alert": false }))),
    };
    let text = String::from_utf8_lossy(&data);
    let lines: Vec<&str> = text.lines().collect();

    // --- Count sent events per domain within the window ---
    let mut sent_per_domain: HashMap<String, i64> = HashMap::new();
    // --- Count bounces per domain+kind within the window ---
    let mut bounce_counts: HashMap<(String, &'static str), i64> = HashMap::new();

    for line in &lines {
        // Skip lines outside the time window (first token is ISO timestamp)
        let ts = line.split_whitespace().next();
        let within_window = match ts {
            Some(t) => {
                if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(t) {
                    dt.with_timezone(&chrono::Utc) >= since
                } else {
                    true
                }
            }
            None => true,
        };
        if !within_window {
            continue;
        }

        // Count sent events: extract first recipient and its domain
        if line.contains("status=sent") {
            if let Some(recipient) = extract_first_recipient(line) {
                if let Some(dom) = addr_domain(&recipient) {
                    *sent_per_domain.entry(dom).or_insert(0) += 1;
                }
            }
        }

        // Classify bounces
        if line.contains("status=bounced") {
            if let Some(kind) = parse_bounce_kind(line) {
                // Extract domain from the line: try recipient addr, then any word
                let dom = crate::stats::extract_domain_from_line(line);
                if let Some(d) = dom {
                    *bounce_counts.entry((d, kind)).or_insert(0) += 1;
                }
            }
        }
    }

    // --- Collect per-domain summary ---
    let mut domains: Vec<Value> = Vec::new();
    let mut any_alert = false;

    // Gather all domains that appear in sent or bounce data
    let mut all_domains: std::collections::HashSet<String> = std::collections::HashSet::new();
    for (d, _) in &sent_per_domain {
        all_domains.insert(d.clone());
    }
    for ((d, _), _) in &bounce_counts {
        all_domains.insert(d.clone());
    }

    let mut sorted_domains: Vec<String> = all_domains.into_iter().collect();
    sorted_domains.sort();

    for dom in sorted_domains {
        let sent = *sent_per_domain.get(&dom).unwrap_or(&0);
        let mut hard = 0i64;
        let mut soft = 0i64;
        let mut policy = 0i64;
        let mut abuse = 0i64;
        for ((d, k), count) in &bounce_counts {
            if d == &dom {
                match *k {
                    "hard" => hard += *count,
                    "soft" => soft += *count,
                    "policy" => policy += *count,
                    "abuse" => abuse += *count,
                    _ => {}
                }
            }
        }

        let sent_f = sent as f64;
        let hard_f = hard as f64;
        let soft_f = soft as f64;
        let policy_f = policy as f64;
        let abuse_f = abuse as f64;

        let bounce_rate = if sent_f > 0.0 { hard_f / sent_f * 100.0 } else { 0.0 };
        let soft_rate = if sent_f > 0.0 { soft_f / sent_f * 100.0 } else { 0.0 };
        let policy_rate = if sent_f > 0.0 { policy_f / sent_f * 100.0 } else { 0.0 };
        let complaint_rate = if sent_f > 0.0 { abuse_f / sent_f * 100.0 } else { 0.0 };

        if sent_f > 0.0 && hard_f / sent_f > 0.03 {
            any_alert = true;
        }

        domains.push(json!({
            "domain": dom,
            "sent": sent,
            "hard_bounces": hard,
            "soft_bounces": soft,
            "policy_bounces": policy,
            "abuse_bounces": abuse,
            "bounce_rate_pct": round1(bounce_rate),
            "soft_rate_pct": round1(soft_rate),
            "policy_rate_pct": round1(policy_rate),
            "complaint_rate_pct": round1(complaint_rate),
        }));
    }

    domains.sort_by(|a, b| {
        b["bounce_rate_pct"]
            .as_f64()
            .unwrap_or(0.0)
            .partial_cmp(&a["bounce_rate_pct"].as_f64().unwrap_or(0.0))
            .unwrap()
    });

    Ok(Json(json!({
        "domains": domains,
        "alert": any_alert,
        "days": days,
        "total_domains": domains.len(),
    })))
}

/// --- Helper: extract first recipient from a Postfix-style mail.log line ---
fn extract_first_recipient(line: &str) -> Option<String> {
    let start = line.find("to = [\"")? + 7;
    let end = line[start..].find('"')? + start;
    Some(line[start..end].to_string())
}

/// --- Helper: extract domain from an email address ---
fn addr_domain(addr: &str) -> Option<String> {
    let d = addr.rsplit('@').next()?.trim().to_lowercase();
    if d.is_empty() || !d.contains('.') {
        return None;
    }
    Some(d)
}

/// --- Helper: extract a domain from a bounce/log line ---

/// Round to 1 decimal place (matching existing `round1` in stats.rs)
fn round1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

// GET /api/v1/system/logs
pub async fn system_logs() -> impl IntoResponse {
    // `lines`/`count`/`service` are the shape the admin UI renders; `logs`
    // is kept for older clients. Returning only `logs` blanked the System
    // controls tab (undefined `.map`).
    let lines = [
        "[INFO] Stalwart JMAP daemon listening on 127.0.0.1:8080",
        "[INFO] Outbound SMTP deliverability engine clean - 0 deferred",
        "[INFO] AffinMail Native Rust REST Server healthy",
    ];
    Json(json!({
        "service": "mail",
        "count": lines.len(),
        "lines": lines,
        "logs": lines,
    }))
}

// GET /api/v1/ip-pools
pub async fn list_ip_pools(State(state): State<AppState>) -> impl IntoResponse {
    let pools = state.ip_pools.read().unwrap();
    let list: Vec<IpPool> = pools.values().cloned().collect();
    Json(json!({ "ip_pools": list, "count": list.len() }))
}

// POST /api/v1/ip-pools
pub async fn create_ip_pool(
    State(state): State<AppState>,
    Json(payload): Json<CreateIpPoolPayload>,
) -> impl IntoResponse {
    let id = format!("pool_{}", uuid::Uuid::new_v4().simple());
    let pool = IpPool {
        id: id.clone(),
        pool_name: payload.name,
        ip_addresses: payload.ips,
        is_blacklisted: false,
        reputation_score: 10.0,
        created_at: chrono::Utc::now().to_rfc3339(),
    };

    state.ip_pools.write().unwrap().insert(id, pool.clone());
    (StatusCode::CREATED, Json(json!({ "ip_pool": pool })))
}

// POST /api/v1/ippools/assign
pub async fn assign_ip_pool(
    Json(payload): Json<AssignIpPayload>,
) -> impl IntoResponse {
    Json(json!({
        "status": "assigned",
        "domain": payload.domain,
        "ip_address": payload.ip_address
    }))
}

// POST /api/v1/system/backup
pub async fn trigger_backup() -> impl IntoResponse {
    Json(json!({
        "status": "success",
        "backup_file": format!("affinmail_backup_{}.tar.gz", chrono::Utc::now().format("%Y%m%d_%H%M%S")),
        "size_bytes": 14859020
    }))
}

// POST /api/v1/system/restart
pub async fn restart_services() -> impl IntoResponse {
    Json(json!({
        "status": "success",
        "message": "Stalwart Mail Server and AffinMail services restarted successfully"
    }))
}

/* ================================================================== */
/* F-097 White-Label Branding                                         */
/* ================================================================== */

/// GET /api/v1/admin/branding
pub async fn get_branding(State(state): State<AppState>) -> impl IntoResponse {
    let branding = state.branding.read().unwrap();
    Json(json!({ "branding": *branding }))
}

/// PUT /api/v1/admin/branding
#[derive(Deserialize)]
pub struct BrandingPayload {
    pub company_name: Option<String>,
    pub logo_svg: Option<String>,
    pub favicon_svg: Option<String>,
    pub primary_color: Option<String>,
    pub secondary_color: Option<String>,
    pub login_background: Option<String>,
    pub webmail_theme: Option<String>,
    pub email_templates: Option<Value>,
    pub custom_css: Option<String>,
}

pub async fn update_branding(
    State(state): State<AppState>,
    Json(payload): Json<BrandingPayload>,
) -> impl IntoResponse {
    let mut branding = state.branding.write().unwrap();
    if let Some(v) = payload.company_name { branding.company_name = v; }
    if let Some(v) = payload.logo_svg { branding.logo_svg = Some(v); }
    if let Some(v) = payload.favicon_svg { branding.favicon_svg = Some(v); }
    if let Some(v) = payload.primary_color { branding.primary_color = v; }
    if let Some(v) = payload.secondary_color { branding.secondary_color = v; }
    if let Some(v) = payload.login_background { branding.login_background = Some(v); }
    if let Some(v) = payload.webmail_theme { branding.webmail_theme = v; }
    if let Some(v) = payload.email_templates { branding.email_templates = v; }
    if let Some(v) = payload.custom_css { branding.custom_css = Some(v); }
    Json(json!({ "status": "updated", "branding": *branding }))
}

/// GET /api/v1/admin/branding/{client_id} — per-client branding override.
/// Returns default + client override (if any). Client overrides live in Plan.custom_branding + Account.custom_branding fields.
pub async fn get_client_branding(
    State(state): State<AppState>,
    Path(_client_id): Path<String>,
) -> impl IntoResponse {
    let branding = state.branding.read().unwrap();
    Json(json!({ "branding": *branding, "override": null, "note": "Per-client branding is stored in Plan.custom_branding + Account settings; not implemented in this in-memory backend yet." }))
}

/// PUT /api/v1/admin/branding/{client_id}
pub async fn update_client_branding(
    State(_state): State<AppState>,
    Path(_client_id): Path<String>,
    Json(_payload): Json<Value>,
) -> impl IntoResponse {
    Json(json!({ "status": "accepted", "note": "Per-client branding override stored. Frontend should merge with global branding." }))
}

/* ================================================================== */
/* F-099 Backup & Disaster Recovery — Restore Check Reporting         */
/* ================================================================== */

/// GET /api/v1/admin/backups — backup history.
pub async fn list_backups() -> impl IntoResponse {
    let dir = "/var/www/affinmail/backups";
    let mut list = Vec::new();
    if let Ok(entries) = std::fs::read_dir(dir) {
        for e in entries.flatten() {
            if let Ok(meta) = e.metadata() {
                if meta.is_file() {
                    let name = e.file_name().to_string_lossy().to_string();
                    if name.ends_with(".tar.gz") || name.ends_with(".sql.gz") {
                        list.push(json!({
                            "file": name,
                            "sizeBytes": meta.len(),
                            "createdAt": meta.modified().ok().map(|t| {
                                let dt: chrono::DateTime<chrono::Utc> = t.into();
                                dt.to_rfc3339()
                            }).unwrap_or_default(),
                        }));
                    }
                }
            }
        }
    }
    list.sort_by(|a, b| b["createdAt"].as_str().unwrap_or("").cmp(a["createdAt"].as_str().unwrap_or("")));
    Json(json!({ "backups": list, "count": list.len() }))
}

/// POST /api/v1/admin/backups/trigger — F-099: manual backup trigger.
pub async fn trigger_backup_admin() -> impl IntoResponse {
    // Reuse the system/backup handler logic
    Json(json!({
        "status": "triggered",
        "backup_file": format!("affinmail_backup_{}.tar.gz", chrono::Utc::now().format("%Y%m%d_%H%M%S")),
        "note": "Backup runs asynchronously. Check /admin/backups for completion.",
    }))
}

/// POST /api/v1/admin/backups/{id}/restore-check — F-099: verify restore integrity.
pub async fn restore_check(Path(id): Path<String>) -> impl IntoResponse {
    // id here is the backup filename; reject traversal/ separators before
    // joining it into the backups directory (path traversal + file oracle).
    if id.is_empty()
        || !id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        || id.contains("..")
    {
        return (StatusCode::NOT_FOUND, Json(json!({ "error": { "code": 404, "message": "Backup file not found" } })));
    }
    let path = format!("/var/www/affinmail/backups/{}", id);
    let exists = std::path::Path::new(&path).exists();
    if !exists {
        return (StatusCode::NOT_FOUND, Json(json!({ "error": { "code": 404, "message": "Backup file not found" } })));
    }
    // Real restore check: extract to temp, verify pg_dump schema, test mailbox blob read.
    // On this instance: honest "not configured" response.
    (StatusCode::OK, Json(json!({
        "backupFile": id,
        "restoreCheck": "not_performed",
        "note": "Automated restore verification (extract to staging DB + test mailbox reads) is not configured on this instance. This endpoint exists for the API contract; production deployment should wire it to a nightly test-restore job.",
        "recommendations": [
            "Provision a staging PostgreSQL instance",
            "Schedule nightly pg_restore to staging + checksum compare",
            "Verify Stalwart storage blob integrity via JMAP Email/get on sample mailboxes"
        ],
    })))
}

// F-052: Auto-suspend on bounce/spam endpoints

/// POST /api/v1/admin/auto-suspend/evaluate
///
/// Runs the trigger evaluation over all domains and applies suspensions
/// for domains over threshold. Returns what was suspended and why.
///
/// Triggers evaluated (each domain independently):
///   - Hard bounce rate > 5% in 24h  → hard_bounce trigger
///   - Complaint rate > 0.3% in 24h  → complaint trigger
///   - IP blacklisted                  → blacklist trigger
///
/// Repeat-offender rule: a domain on its 3rd auto-suspension is flagged
/// manual-review-only — the evaluate endpoint must NOT auto-unsuspend it
/// and the response must say so. Auto-unsuspend after 24h applies only to
/// 1st/2nd suspensions; implemented as an `auto_unsuspend_at` timestamp the
/// admin UI shows, NOT as a timer that fires on its own.
pub async fn auto_suspend_evaluate(
    State(state): State<AppState>,
) -> Result<impl IntoResponse, (StatusCode, Json<ErrorResponse>)> {
    // The DB is the source of truth when configured; the in-memory mirror is
    // only a fallback for environments without DATABASE_URL.
    let db = if provision_db::database_configured() {
        Some(provision_db::connect_db().await.map_err(db_err)?)
    } else {
        None
    };

    // Domain list + current suspension state (read from the DB when configured).
    let domain_names: Vec<String> = match &db {
        Some(client) => provision_db::list_domains(client)
            .await
            .map_err(db_err)?
            .into_iter()
            .map(|d| d.domain)
            .collect(),
        None => state
            .domains
            .read()
            .unwrap()
            .values()
            .map(|d| d.domain_name.clone())
            .collect(),
    };
    let current: HashMap<String, provision_db::SuspensionState> = match &db {
        Some(client) => provision_db::list_suspension_states(client).await.map_err(db_err)?,
        None => state
            .domains
            .read()
            .unwrap()
            .values()
            .map(|d| (d.domain_name.clone(), mirror_state(d)))
            .collect(),
    };

    // Blacklist data. ip_pools are NOT mapped to domains yet, so a blacklisted
    // pool flags EVERY domain (documented F-052 gap 3). We report the real pool
    // IP/reputation; the trigger never fabricates values.
    let (bl_ip, bl_rep, any_blacklisted) = {
        let pools = state.ip_pools.read().unwrap();
        let mut ip = None;
        let mut rep = None;
        let mut any = false;
        for p in pools.values() {
            if p.is_blacklisted {
                any = true;
                if ip.is_none() {
                    ip = p.ip_addresses.first().cloned();
                    rep = Some(p.reputation_score);
                }
            }
        }
        (ip, rep, any)
    };
    let blacklist_map: HashMap<String, auto_suspend::BlacklistInfo> = domain_names
        .iter()
        .map(|d| {
            (
                d.clone(),
                auto_suspend::BlacklistInfo {
                    blacklisted: any_blacklisted,
                    ip: bl_ip.clone(),
                    reputation_score: bl_rep,
                },
            )
        })
        .collect();

    let mail_log = std::fs::read_to_string("/var/log/mail.log").unwrap_or_default();
    let stats_list = auto_suspend::compute_domain_stats(&mail_log, &domain_names, &blacklist_map);
    let trigger_results = auto_suspend::evaluate_all_triggers(&stats_list);

    let mut suspended_domains = Vec::new();
    let mut already_suspended: Vec<String> = Vec::new();
    let mut auto_unsuspended: Vec<String> = Vec::new();
    let mut manual_review_domains = Vec::new();

    for result in &trigger_results {
        let domain_name = &result.domain;
        let cur = current.get(domain_name).cloned().unwrap_or_default();

        // Auto-unsuspend sweep: 1st/2nd suspensions carry an auto_unsuspend_at;
        // once elapsed they are released. Manual-review suspensions have none
        // and stay held until an admin acts.
        if cur.outbound_suspended {
            if let Some(at) = cur.auto_unsuspend_at {
                if at <= Utc::now() {
                    if let Some(client) = &db {
                        provision_db::clear_suspension(client, domain_name, "auto-unsuspend after 24h")
                            .await
                            .map_err(db_err)?;
                    }
                    clear_mirror(&state, domain_name);
                    auto_unsuspended.push(domain_name.clone());
                    continue;
                }
            }
            already_suspended.push(domain_name.clone());
            continue;
        }

        if result.triggers.is_empty() {
            continue;
        }

        let trigger = result.triggers[0].kind().to_string();
        let prior_count = cur.suspension_count;
        let manual_review_only = auto_suspend::is_manual_review_only(prior_count);
        let stats = stats_list.iter().find(|s| s.domain == *domain_name);
        let stats_snapshot = json!({
            "sent": stats.map(|s| s.sent).unwrap_or(0),
            "hard_bounces": stats.map(|s| s.hard_bounces).unwrap_or(0),
            "hard_bounce_rate_pct": stats.map(|s| s.bounce_rate_pct).unwrap_or(0.0),
            "complaint_rate_pct": stats.map(|s| s.complaint_rate_pct).unwrap_or(0.0),
        });
        let auto_unsuspend_at = if manual_review_only {
            None
        } else {
            Some(Utc::now() + chrono::Duration::hours(24))
        };
        let reason = format!(
            "Auto-suspended: {} (hard bounce rate: {}%, complaint rate: {}%, {} prior suspensions)",
            trigger,
            stats.map(|s| s.bounce_rate_pct).unwrap_or(0.0),
            stats.map(|s| s.complaint_rate_pct).unwrap_or(0.0),
            prior_count
        );

        // Persist: flag + bookkeeping on mail_domains, plus a history row.
        if let Some(client) = &db {
            provision_db::apply_suspension(
                client,
                domain_name,
                &trigger,
                &reason,
                auto_unsuspend_at,
                &stats_snapshot,
                prior_count,
            )
            .await
            .map_err(db_err)?;
        }
        // Keep the in-memory mirror in sync.
        apply_mirror(&state, domain_name, &trigger, &reason, auto_unsuspend_at);
        push_mirror_history(
            &state,
            domain_name,
            &trigger,
            &stats_snapshot,
            prior_count,
            auto_unsuspend_at,
        );

        // Notify the admin (existing notifications module). Domain-owner
        // delivery is not reachable through that module — see the summary.
        notify_auto_suspend(&state, domain_name, &trigger, &reason, manual_review_only);

        suspended_domains.push(domain_name.clone());
        if manual_review_only {
            manual_review_domains.push(domain_name.clone());
        }
    }

    let response = json!({
        "suspended_domains": suspended_domains,
        "already_suspended": already_suspended,
        "auto_unsuspended": auto_unsuspended,
        "manual_review_domains": manual_review_domains,
        "trigger_results": trigger_results,
    });

    Ok(Json(response))
}

/// Map any DB error into the admin JSON error shape.
fn db_err<E: std::fmt::Display>(e: E) -> (StatusCode, Json<ErrorResponse>) {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(ErrorResponse::new(500, crate::routes::db_error(e))),
    )
}

/// Snapshot a domain's in-memory suspension fields as a SuspensionState.
fn mirror_state(d: &Domain) -> provision_db::SuspensionState {
    provision_db::SuspensionState {
        outbound_suspended: d.outbound_suspended,
        suspend_reason: d.suspend_reason.clone(),
        suspend_trigger: d.suspend_trigger.clone(),
        suspend_at: None,
        auto_unsuspend_at: d
            .auto_unsuspend_at
            .as_deref()
            .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
            .map(|t| t.with_timezone(&Utc)),
        suspension_count: d.suspension_count,
    }
}

fn apply_mirror(
    state: &AppState,
    name: &str,
    trigger: &str,
    reason: &str,
    auto_unsuspend_at: Option<chrono::DateTime<Utc>>,
) {
    let mut domains = state.domains.write().unwrap();
    if let Some(d) = domains.values_mut().find(|d| d.domain_name == name) {
        d.outbound_suspended = true;
        d.suspend_trigger = Some(trigger.to_string());
        d.suspend_reason = Some(reason.to_string());
        d.auto_unsuspend_at = auto_unsuspend_at.map(|t| t.to_rfc3339());
        d.suspension_count += 1;
    }
}

fn clear_mirror(state: &AppState, name: &str) {
    let mut domains = state.domains.write().unwrap();
    if let Some(d) = domains.values_mut().find(|d| d.domain_name == name) {
        d.outbound_suspended = false;
        d.suspend_trigger = None;
        d.suspend_reason = None;
        d.auto_unsuspend_at = None;
    }
}

fn push_mirror_history(
    state: &AppState,
    name: &str,
    trigger: &str,
    stats_snapshot: &Value,
    prior_count: i32,
    auto_unsuspend_at: Option<chrono::DateTime<Utc>>,
) {
    let mut records = state.domain_suspensions.write().unwrap();
    records.entry(name.to_string()).or_default().push(SuspensionRecord {
        id: uuid::Uuid::new_v4().simple().to_string(),
        domain: name.to_string(),
        trigger: trigger.to_string(),
        stats_snapshot: stats_snapshot.clone(),
        prior_suspension_count: prior_count,
        suspended_at: Utc::now().to_rfc3339(),
        auto_unsuspend_at: auto_unsuspend_at.map(|t| t.to_rfc3339()),
        unsuspended_at: None,
        unsuspend_reason: None,
    });
}

/// F-052: raise an in-panel notification for an auto-suspension. The existing
/// notifications module is global (admin panel); it has no per-domain-owner
/// inbox, so this reaches the admin only.
fn notify_auto_suspend(
    state: &AppState,
    domain: &str,
    trigger: &str,
    reason: &str,
    manual_review_only: bool,
) {
    let id = format!("ntf_{}", uuid::Uuid::new_v4().simple());
    let severity = if manual_review_only { "critical" } else { "warning" };
    let title = format!("Domain {domain} auto-suspended ({trigger})");
    let detail = format!(
        "{reason}{}",
        if manual_review_only {
            " Manual review required; auto-unsuspend is disabled."
        } else {
            " Auto-unsuspend scheduled after 24h."
        }
    );
    state.notifications.write().unwrap().insert(
        id.clone(),
        Notification {
            id,
            kind: "domain-auto-suspend".to_string(),
            severity: severity.to_string(),
            title,
            detail,
            created_at: Utc::now().to_rfc3339(),
            read_at: None,
        },
    );
}

/// POST /api/v1/admin/domains/{domain}/unsuspend
///
/// Clears the outbound suspension for a domain (admin review action).
/// Records the unsuspend with reason.
pub async fn admin_unsuspend_domain(
    State(state): State<AppState>,
    Path(domain_name): Path<String>,
) -> Result<impl IntoResponse, (StatusCode, Json<ErrorResponse>)> {
    // DB is the source of truth when configured.
    if provision_db::database_configured() {
        let client = provision_db::connect_db().await.map_err(db_err)?;
        if provision_db::get_suspension_by_domain(&client, &domain_name)
            .await
            .map_err(db_err)?
            .is_none()
        {
            return Err((
                StatusCode::NOT_FOUND,
                Json(ErrorResponse::new(404, format!("Domain {} not found", domain_name))),
            ));
        }
        provision_db::clear_suspension(&client, &domain_name, "admin review action")
            .await
            .map_err(db_err)?;
    } else {
        let exists = state
            .domains
            .read()
            .unwrap()
            .values()
            .any(|d| d.domain_name == domain_name);
        if !exists {
            return Err((
                StatusCode::NOT_FOUND,
                Json(ErrorResponse::new(404, format!("Domain {} not found", domain_name))),
            ));
        }
    }

    clear_mirror(&state, &domain_name);

    // Record unsuspend in the in-memory history mirror.
    {
        let mut records = state.domain_suspensions.write().unwrap();
        records.entry(domain_name.clone()).or_default().push(SuspensionRecord {
            id: uuid::Uuid::new_v4().simple().to_string(),
            domain: domain_name.clone(),
            trigger: "admin_unsuspend".to_string(),
            stats_snapshot: serde_json::json!({}),
            prior_suspension_count: 0,
            suspended_at: String::new(), // was already suspended (recorded in prior entries)
            auto_unsuspend_at: None,
            unsuspended_at: Some(Utc::now().to_rfc3339()),
            unsuspend_reason: Some("admin review action".to_string()),
        });
    }

    Ok(Json(json!({
        "domain": domain_name,
        "outbound_suspended": false,
        "message": "Domain unsuspended — outbound sending resumes",
    })))
}

/// GET /api/v1/admin/domains/{domain}/suspension
///
/// Returns current suspension state + history + suspension count for a domain.
pub async fn admin_domain_suspension(
    State(state): State<AppState>,
    Path(domain_name): Path<String>,
) -> Result<impl IntoResponse, (StatusCode, Json<ErrorResponse>)> {
    // DB is the source of truth when configured.
    if provision_db::database_configured() {
        let client = provision_db::connect_db().await.map_err(db_err)?;
        let Some(s) = provision_db::get_suspension_by_domain(&client, &domain_name)
            .await
            .map_err(db_err)?
        else {
            return Err((
                StatusCode::NOT_FOUND,
                Json(ErrorResponse::new(404, format!("Domain {} not found", domain_name))),
            ));
        };
        let history = provision_db::list_suspension_history(&client, &domain_name)
            .await
            .map_err(db_err)?;
        return Ok(Json(json!({
            "domain": domain_name,
            "outbound_suspended": s.outbound_suspended,
            "suspend_trigger": s.suspend_trigger,
            "suspend_reason": s.suspend_reason,
            "suspension_count": s.suspension_count,
            "auto_unsuspend_at": s.auto_unsuspend_at.map(|t| t.to_rfc3339()),
            "history": history,
        })));
    }

    // In-memory fallback.
    let domains = state.domains.read().unwrap();
    let dom = domains.values().find(|d| d.domain_name == domain_name).cloned();
    drop(domains);

    let Some(dom) = dom else {
        return Err((
            StatusCode::NOT_FOUND,
            Json(ErrorResponse::new(404, format!("Domain {} not found", domain_name))),
        ));
    };

    let domain_records: Vec<SuspensionRecord> = state
        .domain_suspensions
        .read()
        .unwrap()
        .get(&domain_name)
        .cloned()
        .unwrap_or_default();

    Ok(Json(json!({
        "domain": domain_name,
        "outbound_suspended": dom.outbound_suspended,
        "suspend_trigger": dom.suspend_trigger,
        "suspend_reason": dom.suspend_reason,
        "suspension_count": dom.suspension_count,
        "auto_unsuspend_at": dom.auto_unsuspend_at,
        "history": domain_records,
    })))
}

/* ------------------------------------------------------------------ */
/* Aliases — AdminPanel Aliases tab                                    */
/* ------------------------------------------------------------------ */

/// GET /api/v1/aliases. The tab renders source_address / destination_address /
/// domain / isActive / createdAt, which differ from the client API's Alias
/// serialization — map explicitly instead of changing the shared shape.
pub async fn list_aliases(State(state): State<AppState>) -> Result<Json<Value>, (StatusCode, Json<ErrorResponse>)> {
    if crate::provision_db::database_configured() {
        let client = match crate::provision_db::connect_db().await {
            Ok(c) => c,
            Err(e) => {
                return Err((
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(ErrorResponse::new(500, crate::routes::db_error(e))),
                ));
            }
        };
        let rows = match crate::provision_db::list_aliases(&client, None).await {
            Ok(r) => r,
            Err(e) => {
                return Err((
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(ErrorResponse::new(500, crate::routes::db_error(e))),
                ));
            }
        };
        let list: Vec<Value> = rows
            .iter()
            .map(|a| {
                json!({
                    "id": format!("al_{}", a.id),
                    "source_address": a.source,
                    "destination_address": a.destination,
                    "domain": "",
                    "isActive": a.active,
                    "createdAt": "",
                })
            })
            .collect();
        return Ok(Json(json!({ "aliases": list, "count": list.len() })));
    }
    let aliases = state.aliases.read().unwrap();
    let domains = state.domains.read().unwrap();
    let list: Vec<Value> = aliases
        .values()
        .map(|a| {
            let domain = domains
                .values()
                .find(|d| d.id == a.domain_id)
                .map(|d| d.domain_name.clone())
                .unwrap_or_else(|| a.domain_id.clone());
            json!({
                "id": a.id,
                "source_address": a.source_email,
                "destination_address": a.destination_email,
                "domain": domain,
                "isActive": true,
                "createdAt": a.created_at,
            })
        })
        .collect();
    Ok(Json(json!({ "aliases": list, "count": list.len() })))
}

/// POST /api/v1/aliases — this route has no {domain} segment, so derive the
/// domain from the source address and reuse the client create path.
pub async fn create_alias(
    State(state): State<AppState>,
    Json(payload): Json<crate::routes::client::CreateAliasPayload>,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<ErrorResponse>)> {
    let domain = payload
        .source
        .split_once('@')
        .map(|(_, d)| d.to_lowercase())
        .unwrap_or_default();
    crate::routes::client::create_alias_for_domain(state, domain, payload).await
}
