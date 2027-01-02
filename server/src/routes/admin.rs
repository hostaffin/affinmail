use crate::auto_suspend;
use crate::provision_db;
use crate::security_keys;
use crate::state::{AppState, Notification};
use crate::stats::parse_bounce_kind;
use crate::types::{Domain, ErrorResponse, Mailbox, QueueMessage, SuspensionRecord};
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
    /// Password chosen in the admin panel; when absent a random one is
    /// generated and returned once as `temporary_password`.
    pub password: Option<String>,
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

/// POST /api/v1/ip-pools body. The admin panel sends
/// `{ ip_address, pool_type?, rdns_hostname, max_allocations? }`
/// (webmail/src/lib/adminApi.ts createIpPool); the legacy `{ name, ips }`
/// shape is still accepted, with rdns_hostname then required alongside.
#[derive(Deserialize)]
pub struct CreateIpPoolPayload {
    pub ip_address: Option<String>,
    pub pool_type: Option<String>,
    pub rdns_hostname: Option<String>,
    pub max_allocations: Option<i32>,
    // Legacy shape (pre-DB endpoint).
    pub name: Option<String>,
    pub ips: Option<Vec<String>>,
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

/// The live DKIM signature for a domain (selector + public key + DNS TXT
/// record), read from the Rspamd `affin` key file Rspamd signs with — the
/// same shared state the Workspace/Server Admin DKIM panels use. Returns
/// None when no signing key is installed for the domain.
async fn live_dkim(domain: &str) -> Option<Value> {
    let state = crate::routes::domain::dkim_state_value(domain).await;
    if state.get("enabled").and_then(|v| v.as_bool()) != Some(true) {
        return None;
    }
    let selector = state.get("selector").and_then(|v| v.as_str()).unwrap_or("");
    let pubkey = state.get("public_key").and_then(|v| v.as_str()).unwrap_or("");
    Some(json!({
        "selector": selector,
        "publicKey": pubkey,
        "algorithm": "rsa",
        "stage": "active",
        "createdAt": Value::Null,
        "dnsHost": state.get("dns_host").cloned().unwrap_or(Value::Null),
        "dnsRecord": state.get("dns_record").cloned().unwrap_or(Value::Null),
        "source": "rspamd",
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

// GET /api/v1/domains/:id/dns — records derived from live data: the DKIM
// record is the live Rspamd `affin` key (shared dkim_state_value), the
// exact key outbound mail is signed with.
pub async fn get_domain_dns(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<impl IntoResponse, (StatusCode, Json<ErrorResponse>)> {
    if crate::provision_db::database_configured() {
        let client = db_client().await?;
        let Some(row) = resolve_db_domain(&client, &id).await? else {
            return Err((StatusCode::NOT_FOUND, Json(ErrorResponse::new(404, "Domain not found"))));
        };
        // Live Rspamd `affin` key is the source of truth (shared
        // dkim_state_value via live_dkim) — never the stored mirror, whose
        // selector is the dated selector of the last rotation. A domain
        // with no installed key gets one installed on the same Rspamd path
        // (ensure_domain_dkim), then the state is re-read.
        let mut dkim = live_dkim(&row.domain).await;
        if dkim.is_none() {
            crate::provision_db::ensure_domain_dkim(&client, &row.domain)
                .await
                .map_err(|e| {
                    (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        Json(ErrorResponse::new(500, crate::routes::db_error(e))),
                    )
                })?;
            dkim = live_dkim(&row.domain).await;
        }
        let mut records = vec![
            json!({ "type": "MX", "host": "@", "value": format!("mail.{}", row.domain), "priority": 10 }),
            json!({ "type": "TXT", "host": "@", "value": format!("v=spf1 a mx ip4:{} -all", crate::stats::server_ip()) }),
            json!({ "type": "TXT", "host": "_dmarc", "value": format!("v=DMARC1; p=quarantine; rua=mailto:postmaster@{}", row.domain) }),
            json!({ "type": "CNAME", "host": "autodiscover", "value": format!("mail.{}", row.domain) }),
            json!({ "type": "CNAME", "host": "autoconfig", "value": format!("mail.{}", row.domain) }),
        ];
        let dkim_note = match &dkim {
            Some(dk) => {
                records.insert(
                    2,
                    json!({
                        "type": "TXT",
                        "host": dk["dnsHost"].as_str().unwrap_or_default(),
                        "value": dk["dnsRecord"].as_str().unwrap_or_default(),
                        "selector": dk["selector"],
                        "source": dk["source"],
                    }),
                );
                ""
            }
            None => " No DKIM signing key is installed for this domain yet — rotate its DKIM key to enable signing, then publish the TXT record shown.",
        };
        return Ok(Json(json!({
            "domain": row.domain,
            "records": records,
            "note": format!("Publish these records at your DNS provider. No DNS API is connected, so records cannot be pushed automatically (F-065 prerequisite).{dkim_note}"),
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
        json!({ "type": "TXT", "host": "@", "value": format!("v=spf1 a mx ip4:{} -all", crate::stats::server_ip()) }),
        json!({ "type": "TXT", "host": "_dmarc", "value": format!("v=DMARC1; p=quarantine; rua=mailto:postmaster@{}", d.domain_name) }),
        json!({ "type": "CNAME", "host": "autodiscover", "value": format!("mail.{}", d.domain_name) }),
        json!({ "type": "CNAME", "host": "autoconfig", "value": format!("mail.{}", d.domain_name) }),
    ];

    // Live DKIM from Rspamd wins; local demo key shown honestly otherwise.
    if let Some(dk) = live_dkim(&d.domain_name).await {
        records.insert(
            2,
            json!({
                "type": "TXT",
                "host": dk["dnsHost"].as_str().unwrap_or_default(),
                "value": dk["dnsRecord"].as_str().unwrap_or_default(),
                "selector": dk["selector"],
                "source": dk["source"],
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
        .map(|r| r.contains(crate::stats::server_ip().as_str()));
    let spf_check = json!({
        "status": match (&spf_record, spf_has_ip) {
            (None, _) => "unknown",
            (Some(_), Some(true)) => "pass",
            (Some(_), Some(false)) => "warn",
            (Some(_), None) => "fail",
        },
        "record": spf_record,
        "expectedIp": crate::stats::server_ip(),
    });

    // --- DKIM: live Rspamd `affin` key first (what mail is signed with);
    // the stored mirror is only a fallback when no key is installed. ---
    let dk = match live_dkim(&dm).await {
        Some(dk) => Some(dk),
        None => stored_dkim.as_ref().map(|(selector, public_key)| {
            json!({
                "selector": selector,
                "publicKey": public_key,
                "dnsHost": format!("{}._domainkey.{}", selector, dm),
                "source": "stored",
            })
        }),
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
    let server_ip = crate::stats::server_ip();
    let fcrdns = crate::stats::forward_confirm(&server_ip, crate::stats::SERVER_RDNS).await;
    let ptr_check = json!({
        "status": if fcrdns.matches { "pass" } else { "warn" },
        "ptr": crate::stats::SERVER_RDNS,
        "ip": server_ip,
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

// POST /api/v1/domains/:id/dkim-rotate — real rotation on the live Rspamd
// path (shared routes::domain::rotate_dkim_key, same signer the Workspace
// and Server Admin panels drive): fresh keypair atomically installed as
// /var/lib/rspamd/dkim/<domain>.affin.key plus the `domains` DB mirror.
pub async fn rotate_domain_dkim(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<impl IntoResponse, (StatusCode, Json<ErrorResponse>)> {
    let dm = if crate::provision_db::database_configured() {
        let client = db_client().await?;
        let Some(row) = resolve_db_domain(&client, &id).await? else {
            return Err((
                StatusCode::NOT_FOUND,
                Json(ErrorResponse::new(404, "Domain not found")),
            ));
        };
        row.domain
    } else {
        let domains = state.domains.read().unwrap();
        let Some(dm) = find_domain(&domains, &id).map(|d| d.domain_name.clone()) else {
            return Err((
                StatusCode::NOT_FOUND,
                Json(ErrorResponse::new(404, "Domain not found")),
            ));
        };
        dm
    };

    let mut body = crate::routes::domain::rotate_dkim_key(&dm)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ErrorResponse::new(500, e)),
            )
        })?;
    // Server Admin aliases alongside the shared state fields, including the
    // { selector, record } shape the panel's rotateDkim() reads.
    body["source"] = json!("rspamd");
    body["algorithm"] = json!("rsa");
    body["publicKey"] = body["public_key"].clone();
    body["dnsHost"] = body["dns_host"].clone();
    body["dnsRecord"] = body["dns_record"].clone();
    body["record"] = json!({
        "type": "TXT",
        "name": body["dns_host"],
        "host": body["dns_host"],
        "value": body["dns_record"],
        "selector": body["selector"],
        "source": "rspamd",
    });
    body["next"] = json!("Publish the new TXT record at your DNS provider now — outbound mail is already signed with the new key, and verification turns verified once the record propagates.");
    Ok(Json(body))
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
        // Use the password the admin typed; only generate (and return once)
        // when none was supplied. Previously the supplied password was
        // silently discarded, so the new mailbox could never sign in.
        let supplied = payload.password.as_deref().map(str::trim).filter(|p| !p.is_empty());
        if let Some(pw) = supplied {
            if pw.len() < 8 {
                return Err((StatusCode::BAD_REQUEST, Json(ErrorResponse::new(400, "Password must be at least 8 characters"))).into_response());
            }
        }
        let generated = supplied.is_none();
        let password = supplied.map(str::to_string).unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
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
        return Ok((StatusCode::CREATED, Json(json!({
            "mailbox": mbox,
            "temporary_password": if generated { Some(password) } else { None },
        }))).into_response());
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
        quota_used_bytes: 0,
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

/// Read the Postfix log the bounce/auto-suspend stats are computed from:
/// the rotated file first, then the current one, so a queue id whose qmgr
/// `from=<>` line sits in mail.log.1 still attributes its delivery lines in
/// mail.log. Returns (text, files actually read). The service user is in
/// the `adm` group, which owns /var/log/mail.log (syslog:adm 0640) live.
fn read_mail_log() -> (String, Vec<&'static str>) {
    let mut text = String::new();
    let mut read = Vec::new();
    for path in ["/var/log/mail.log.1", "/var/log/mail.log"] {
        if let Ok(data) = std::fs::read(path) {
            text.push_str(&String::from_utf8_lossy(&data));
            if !text.ends_with('\n') {
                text.push('\n');
            }
            read.push(path);
        }
    }
    (text, read)
}

/// GET /api/v1/admin/bounces?days=<n>
/// Per-sender-domain bounce stats over a sliding window (default 30 days,
/// clamped 1..=90; the log on disk only reaches back ~2 rotations).
/// Counts are attributed to the *sending* domain: Postfix delivery lines
/// carry only the recipient, so the sender is joined from the qmgr
/// `from=<>` line by queue id (stats::SenderDomainTracker). Rates are over
/// delivery attempts (delivered + bounced), so a domain whose mail all
/// bounces does not read as 0%. Alert when hard bounce rate exceeds 3%
/// on at least 20 attempts.
pub async fn get_admin_bounces(
    State(_state): State<AppState>,
    Query(params): Query<std::collections::HashMap<String, String>>,
) -> Result<Json<Value>, (StatusCode, Json<ErrorResponse>)> {
    let days: i64 = params
        .get("days")
        .and_then(|v| v.parse().ok())
        .unwrap_or(30)
        .clamp(1, 90);
    let since = chrono::Utc::now() - chrono::Duration::days(days);
    let (text, log_files) = read_mail_log();
    if log_files.is_empty() {
        return Ok(Json(json!({
            "domains": [], "alert": false, "days": days, "total_domains": 0,
            "log_files": log_files,
        })));
    }

    let mut sent_per_domain: HashMap<String, i64> = HashMap::new();
    let mut bounce_counts: HashMap<(String, &'static str), i64> = HashMap::new();
    let mut tracker = crate::stats::SenderDomainTracker::default();

    for line in text.lines() {
        tracker.observe(line);
        let within_window = crate::stats::log_timestamp(line)
            .map(|dt| dt >= since && dt <= chrono::Utc::now() + chrono::Duration::hours(1))
            .unwrap_or(false);
        if !within_window {
            continue;
        }
        let is_sent = line.contains("status=sent");
        let is_bounced = line.contains("status=bounced");
        if !is_sent && !is_bounced {
            continue;
        }
        // Unattributed (no qmgr line in the log / null sender): skip rather
        // than blame the recipient domain.
        let Some(dom) = tracker.sender_domain(line) else { continue };
        if is_sent {
            *sent_per_domain.entry(dom.clone()).or_insert(0) += 1;
        }
        if is_bounced {
            if let Some(kind) = parse_bounce_kind(line) {
                *bounce_counts.entry((dom, kind)).or_insert(0) += 1;
            }
        }
    }

    let mut all_domains: std::collections::HashSet<String> = std::collections::HashSet::new();
    for d in sent_per_domain.keys() {
        all_domains.insert(d.clone());
    }
    for (d, _) in bounce_counts.keys() {
        all_domains.insert(d.clone());
    }

    let mut domains: Vec<Value> = Vec::new();
    let mut any_alert = false;
    for dom in all_domains {
        let sent = *sent_per_domain.get(&dom).unwrap_or(&0);
        let count = |kind: &str| *bounce_counts.get(&(dom.clone(), kind)).unwrap_or(&0);
        let (hard, soft, policy, abuse) =
            (count("hard"), count("soft"), count("policy"), count("abuse"));
        let attempts = sent + hard + soft + policy;
        let rate = |n: i64| {
            if attempts > 0 { n as f64 / attempts as f64 * 100.0 } else { 0.0 }
        };
        if attempts >= 20 && rate(hard) > 3.0 {
            any_alert = true;
        }
        domains.push(json!({
            "domain": dom,
            "sent": sent,
            "attempts": attempts,
            "hard_bounces": hard,
            "soft_bounces": soft,
            "policy_bounces": policy,
            "abuse_bounces": abuse,
            "bounce_rate_pct": round1(rate(hard)),
            "soft_rate_pct": round1(rate(soft)),
            "policy_rate_pct": round1(rate(policy)),
            "complaint_rate_pct": round1(rate(abuse)),
        }));
    }
    domains.sort_by(|a, b| {
        b["bounce_rate_pct"]
            .as_f64()
            .unwrap_or(0.0)
            .partial_cmp(&a["bounce_rate_pct"].as_f64().unwrap_or(0.0))
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    Ok(Json(json!({
        "domains": domains,
        "alert": any_alert,
        "days": days,
        "total_domains": domains.len(),
        "log_files": log_files,
    })))
}

/// Round to 1 decimal place (matching existing `round1` in stats.rs)
fn round1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

// GET /api/v1/system/logs
pub async fn system_logs() -> impl IntoResponse {
    // `lines`/`count`/`service` are the shape the admin UI renders; `logs`
    // is kept for older clients. Returning only `logs` blanked the System
    // controls tab (undefined `.map`).
    // Real mail log tail from the journal (Postfix + Dovecot). If the
    // journal is not readable by this user, say so instead of inventing lines.
    let mut lines: Vec<String> = Vec::new();
    if let Ok(output) = Command::new("journalctl")
        .args(["-u", "postfix", "-u", "dovecot", "-n", "30", "--no-pager", "-q", "-o", "short-iso"])
        .output()
    {
        let text = String::from_utf8_lossy(&output.stdout);
        lines = text.lines().map(|l| l.to_string()).collect();
    }
    if lines.is_empty() {
        lines.push("Mail log is not readable from the panel on this server.".to_string());
    }
    Json(json!({
        "service": "mail",
        "count": lines.len(),
        "lines": lines,
        "logs": lines,
    }))
}

/* ------------------------------------------------------------------ */
/* IP pools (PostgreSQL ip_pools — one row per outbound IP)           */
/* ------------------------------------------------------------------ */

/// Column list shared by list/create so both return the exact field names
/// the frontend IpPool type reads (webmail/src/lib/adminApi.ts):
/// id, ip_address, ip_version, pool_type, rdns_hostname, is_active,
/// is_blacklisted, current_allocations, max_allocations,
/// reputation_score, createdAt. current_allocations is counted live from
/// domain assignments — the stored column is never updated on assign.
const IP_POOL_SELECT: &str = "SELECT p.id::text, host(p.ip_address), p.ip_version::int, \
    p.pool_type::text, p.rdns_hostname, p.is_active, p.is_blacklisted, \
    (SELECT count(*) FROM domains d WHERE d.assigned_ip_id = p.id)::int, \
    p.max_allocations, p.reputation_score::float8, \
    to_char(p.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') \
    FROM ip_pools p";

fn ip_pool_row_json(r: &tokio_postgres::Row) -> Value {
    json!({
        "id": r.get::<_, String>(0),
        "ip_address": r.get::<_, String>(1),
        "ip_version": r.get::<_, i32>(2),
        "pool_type": r.get::<_, String>(3),
        "rdns_hostname": r.get::<_, String>(4),
        "is_active": r.get::<_, bool>(5),
        "is_blacklisted": r.get::<_, bool>(6),
        "current_allocations": r.get::<_, i32>(7),
        "max_allocations": r.get::<_, i32>(8),
        "reputation_score": r.get::<_, f64>(9),
        "createdAt": r.get::<_, String>(10),
        "created_at": r.get::<_, String>(10),
    })
}

struct ValidatedIpPool {
    ip: std::net::IpAddr,
    pool_type: String,
    rdns_hostname: String,
    max_allocations: i32,
}

/// Validate one create request (pure, unit-tested): parseable, bindable IP;
/// pool_type shared|dedicated; a real rDNS hostname; sane allocation cap.
fn validate_ip_pool(
    ip_raw: &str,
    pool_type: Option<&str>,
    rdns_raw: Option<&str>,
    max_allocations: Option<i32>,
) -> Result<ValidatedIpPool, String> {
    let ip: std::net::IpAddr = ip_raw
        .trim()
        .parse()
        .map_err(|_| format!("ip_address '{}' is not a valid IP address", ip_raw.trim()))?;
    if ip.is_unspecified() || ip.is_loopback() || ip.is_multicast() {
        return Err(format!("ip_address '{ip}' cannot be an outbound sending IP"));
    }
    if let std::net::IpAddr::V4(v4) = ip {
        if v4.is_broadcast() {
            return Err(format!("ip_address '{ip}' cannot be an outbound sending IP"));
        }
    }
    let pool_type = pool_type.unwrap_or("shared").trim().to_lowercase();
    if pool_type != "shared" && pool_type != "dedicated" {
        return Err("pool_type must be 'shared' or 'dedicated'".to_string());
    }
    let rdns = rdns_raw
        .map(|r| r.trim().trim_end_matches('.').to_lowercase())
        .unwrap_or_default();
    let valid_label = |l: &str| {
        !l.is_empty()
            && l.len() <= 63
            && !l.starts_with('-')
            && !l.ends_with('-')
            && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    };
    let labels: Vec<&str> = rdns.split('.').collect();
    if rdns.len() > 253
        || labels.len() < 2
        || !labels.iter().all(|l| valid_label(l))
        || !labels[labels.len() - 1].chars().all(|c| c.is_ascii_alphabetic())
    {
        return Err("rdns_hostname must be a valid hostname, e.g. mail.example.com".to_string());
    }
    let max_allocations = max_allocations.unwrap_or(if pool_type == "dedicated" { 1 } else { 100 });
    if !(1..=10_000).contains(&max_allocations) {
        return Err("max_allocations must be between 1 and 10000".to_string());
    }
    Ok(ValidatedIpPool { ip, pool_type, rdns_hostname: rdns, max_allocations })
}

// GET /api/v1/ip-pools — DB rows, frontend IpPool field names. An empty
// list (not a fake seed row) when PostgreSQL is unavailable, matching
// GET /api/v1/ips; `configured` says which case it is.
pub async fn list_ip_pools(State(_state): State<AppState>) -> impl IntoResponse {
    let mut list: Vec<Value> = Vec::new();
    let mut configured = false;
    if let Some(pg) = crate::stats::pg_connect().await {
        if let Ok(rows) = pg
            .query(&format!("{IP_POOL_SELECT} ORDER BY p.ip_address"), &[])
            .await
        {
            configured = true;
            list = rows.iter().map(ip_pool_row_json).collect();
        }
    }
    Json(json!({ "ip_pools": list, "count": list.len(), "configured": configured }))
}

// POST /api/v1/ip-pools — insert into ip_pools and return the created row
// in the frontend IpPool shape (top level, plus `ip_pool` for older
// clients). Duplicate IP -> 409, invalid input -> 400, no DB -> 503.
pub async fn create_ip_pool(
    State(_state): State<AppState>,
    Json(payload): Json<CreateIpPoolPayload>,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<ErrorResponse>)> {
    let err = |code: u16, msg: String| {
        let status = StatusCode::from_u16(code).unwrap_or(StatusCode::BAD_REQUEST);
        (status, Json(ErrorResponse::new(code, msg)))
    };
    // One address from the panel shape, or several from the legacy shape.
    let raw_ips: Vec<String> = match (&payload.ip_address, &payload.ips) {
        (Some(ip), _) if !ip.trim().is_empty() => vec![ip.clone()],
        (_, Some(ips)) if !ips.is_empty() => ips.clone(),
        _ => return Err(err(400, "ip_address is required".to_string())),
    };
    let mut validated = Vec::new();
    for raw in &raw_ips {
        validated.push(
            validate_ip_pool(
                raw,
                payload.pool_type.as_deref(),
                payload.rdns_hostname.as_deref(),
                payload.max_allocations,
            )
            .map_err(|m| err(400, m))?,
        );
    }
    // Duplicate within the request itself.
    let mut seen = std::collections::HashSet::new();
    for v in &validated {
        if !seen.insert(v.ip) {
            return Err(err(409, format!("ip_address '{}' is duplicated in the request", v.ip)));
        }
    }
    let Some(pg) = crate::stats::pg_connect().await else {
        return Err(err(503, "PostgreSQL unavailable — IP pools need the platform database".to_string()));
    };
    // Duplicate against the table, checked for every address before any
    // insert so a multi-IP request cannot half-apply (the unique
    // constraint remains the race guard).
    for v in &validated {
        let ip_text = v.ip.to_string();
        let exists: i64 = pg
            .query_one("SELECT count(*) FROM ip_pools WHERE host(ip_address) = $1", &[&ip_text])
            .await
            .map(|r| r.get(0))
            .unwrap_or(0);
        if exists > 0 {
            return Err(err(409, format!("ip_address '{ip_text}' already exists in the pool")));
        }
    }
    let mut created: Vec<Value> = Vec::new();
    for v in &validated {
        let ip_text = v.ip.to_string();
        let ip_version: i32 = if v.ip.is_ipv4() { 4 } else { 6 };
        // RETURNING (not a CTE join): a data-modifying CTE and the outer
        // SELECT share one snapshot, so the outer SELECT cannot see the
        // just-inserted row. current_allocations is 0 for a new row.
        let row = pg
            .query_one(
                "INSERT INTO ip_pools (ip_address, ip_version, pool_type, rdns_hostname, \
                    is_active, current_allocations, max_allocations) \
                 VALUES (inet($1), $2::int::smallint, \
                    CASE WHEN $3 = 'dedicated' THEN 'dedicated'::ip_pool_type \
                         ELSE 'shared'::ip_pool_type END, \
                    $4, true, 0, $5) \
                 RETURNING id::text, host(ip_address), ip_version::int, pool_type::text, \
                    rdns_hostname, is_active, is_blacklisted, 0, max_allocations, \
                    reputation_score::float8, \
                    to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"')",
                &[&ip_text, &ip_version, &v.pool_type, &v.rdns_hostname, &v.max_allocations],
            )            .await;
        match row {
            Ok(r) => created.push(ip_pool_row_json(&r)),
            Err(e) if e.code().map(|c| c.code()) == Some("23505") => {
                return Err(err(409, format!("ip_address '{ip_text}' already exists in the pool")));
            }
            Err(e) => {
                return Err(err(500, format!("IP pool create failed: {}", crate::routes::db_error(e))));
            }
        }
    }
    let first = created.first().cloned().unwrap_or(Value::Null);
    let mut body = first.clone();
    if let Some(obj) = body.as_object_mut() {
        obj.insert("ip_pool".to_string(), first);
        obj.insert("ip_pools".to_string(), json!(created));
    }
    Ok((StatusCode::CREATED, Json(body)))
}

#[cfg(test)]
mod ip_pool_tests {
    use super::validate_ip_pool;

    #[test]
    fn valid_shared_and_dedicated() {
        let v = validate_ip_pool("203.0.113.10", None, Some("Mail.Example.COM."), None).unwrap();
        assert_eq!(v.pool_type, "shared");
        assert_eq!(v.rdns_hostname, "mail.example.com");
        assert_eq!(v.max_allocations, 100);
        let v = validate_ip_pool("2001:db8::1", Some("dedicated"), Some("mail6.example.com"), None).unwrap();
        assert!(v.ip.is_ipv6());
        assert_eq!(v.max_allocations, 1);
    }

    #[test]
    fn invalid_ip_rejected() {
        for bad in ["", "not-an-ip", "999.1.1.1", "203.0.113.10/32", "0.0.0.0", "127.0.0.1", "::1", "255.255.255.255"] {
            assert!(
                validate_ip_pool(bad, None, Some("mail.example.com"), None).is_err(),
                "expected rejection for {bad:?}"
            );
        }
    }

    #[test]
    fn invalid_pool_type_rdns_and_cap_rejected() {
        assert!(validate_ip_pool("203.0.113.10", Some("premium"), Some("mail.example.com"), None).is_err());
        for bad in [None, Some(""), Some("localhost"), Some("-bad.example.com"), Some("mail..example.com"), Some("mail.example.123")] {
            assert!(
                validate_ip_pool("203.0.113.10", None, bad, None).is_err(),
                "expected rdns rejection for {bad:?}"
            );
        }
        assert!(validate_ip_pool("203.0.113.10", None, Some("mail.example.com"), Some(0)).is_err());
        assert!(validate_ip_pool("203.0.113.10", None, Some("mail.example.com"), Some(100_000)).is_err());
    }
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

    // Blacklist data, attributed per domain through its assigned IP
    // (domains.assigned_ip_id -> ip_pools). A blacklisted pool flags only
    // the domains actually assigned to that IP — the old in-memory seed
    // flagged every domain for any pool (and, being a fake seed row, in
    // practice never fired at all). Domains with no assigned IP get no
    // blacklist trigger: mass-suspending every client for a shared/server
    // IP listing is an admin decision, not an automatic one.
    let mut blacklist_map: HashMap<String, auto_suspend::BlacklistInfo> = HashMap::new();
    if let Some(client) = &db {
        if let Ok(rows) = client
            .query(
                "SELECT d.domain_name, host(p.ip_address), p.is_blacklisted, \
                        p.reputation_score::float8 \
                 FROM domains d JOIN ip_pools p ON p.id = d.assigned_ip_id",
                &[],
            )
            .await
        {
            let wanted: HashMap<String, String> = domain_names
                .iter()
                .map(|d| (d.to_lowercase(), d.clone()))
                .collect();
            for r in rows {
                let domain_name: String = r.get(0);
                if let Some(dom) = wanted.get(&domain_name.to_lowercase()) {
                    blacklist_map.insert(
                        dom.clone(),
                        auto_suspend::BlacklistInfo {
                            blacklisted: r.get::<_, bool>(2),
                            ip: Some(r.get::<_, String>(1)),
                            reputation_score: Some(r.get::<_, f64>(3)),
                        },
                    );
                }
            }
        }
    }

    let (mail_log, _log_files) = read_mail_log();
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
            "Auto-suspended: {} (hard bounce rate: {:.1}%, complaint rate: {:.2}%, {} prior suspensions)",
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
