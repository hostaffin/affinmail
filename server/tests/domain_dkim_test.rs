// P4 per-domain DKIM integration tests (:2083 domain panel).
//
// Exercises GET /api/v1/domain/dkim and POST /api/v1/domain/dkim/rotate against
// a PostgreSQL scratch database and the real Rspamd DKIM key dir. Set
// DOMAIN_DKIM_TEST_DATABASE_URL (or P2_TEST_DATABASE_URL / JMAP_TEST_DATABASE_URL
// / PLAN_LIMITS_TEST_DATABASE_URL / SUSPENSION_TEST_DATABASE_URL). When none is
// set the tests skip — never point this at the live `affinmail` database.
//
// Throwaway *.example.invalid domains only. Each test removes the key files it
// created for its OWN domain; it never touches another domain's key.

use affinmail_server::{create_app, state::AppState, types::DomainSession};
use axum::{
    body::Body,
    http::{Request, StatusCode},
    Router,
};
use http_body_util::BodyExt;
use serde_json::Value;
use tokio_postgres::{Client, NoTls};
use tower::ServiceExt;

fn test_db_url() -> Option<String> {
    for key in [
        "DOMAIN_DKIM_TEST_DATABASE_URL",
        "P2_TEST_DATABASE_URL",
        "JMAP_TEST_DATABASE_URL",
        "PLAN_LIMITS_TEST_DATABASE_URL",
        "SUSPENSION_TEST_DATABASE_URL",
    ] {
        if let Ok(v) = std::env::var(key) {
            if !v.trim().is_empty() {
                return Some(v);
            }
        }
    }
    None
}

/// Point the app at the scratch DB so handlers take the database-backed path.
fn arm_db() -> Option<String> {
    let url = test_db_url()?;
    std::env::set_var("DATABASE_URL", &url);
    Some(url)
}

async fn db(url: &str) -> Client {
    let (client, connection) = tokio_postgres::connect(url, NoTls)
        .await
        .expect("connect scratch db");
    tokio::spawn(async move {
        let _ = connection.await;
    });
    affinmail_server::provision_db::ensure_plan_limit_schema(&client)
        .await
        .expect("ensure plan-limit schema");
    client
}

async fn domains_table_exists(client: &Client) -> bool {
    client
        .query_one("SELECT to_regclass('public.domains') IS NOT NULL", &[])
        .await
        .map(|r| r.get::<_, bool>(0))
        .unwrap_or(false)
}

async fn seed_domain(client: &Client, domain: &str) -> i32 {
    let _ = client
        .execute("DELETE FROM mail_domains WHERE domain = $1", &[&domain])
        .await;
    let row = client
        .query_one(
            "INSERT INTO mail_domains (domain, active) VALUES ($1, TRUE) RETURNING id",
            &[&domain],
        )
        .await
        .expect("seed domain");
    row.get(0)
}

async fn wipe(client: &Client, domain: &str) {
    let _ = client
        .execute("DELETE FROM mail_domains WHERE domain = $1", &[&domain])
        .await;
    if domains_table_exists(client).await {
        let _ = client
            .execute("DELETE FROM domains WHERE domain_name = $1", &[&domain])
            .await;
    }
    let _ = affinmail_server::security_keys::delete_all_dkim_keys_for_domain(domain);
}

fn app_with_domain_session(domain_id: i32, token: &str, domain: &str) -> Router {
    let state = AppState::new_for_tests();
    state.domain_sessions.write().unwrap().insert(
        token.to_string(),
        DomainSession {
            token: token.to_string(),
            domain_id,
            domain: domain.to_string(),
            email: format!("owner@{domain}"),
            created_at: chrono::Utc::now().to_rfc3339(),
            expires_at: chrono::Utc::now().timestamp() + affinmail_server::types::DOMAIN_SESSION_TTL_SECS,
            security_token: String::new(),
        },
    );
    create_app(state)
}

async fn call(
    app: &Router,
    method: &str,
    uri: &str,
    token: Option<&str>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(t) = token {
        builder = builder.header("Authorization", format!("Bearer {t}"));
    }
    let request = builder.body(Body::empty()).unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, value)
}

/// No private key material may ever appear in a response body.
fn assert_no_private_key(body: &Value) {
    let s = serde_json::to_string(body).unwrap_or_default();
    assert!(!s.contains("PRIVATE KEY"), "private key leaked: {s}");
    assert!(!s.contains("BEGIN "), "PEM leaked: {s}");
}

#[tokio::test]
async fn state_is_disabled_without_a_key() {
    let Some(url) = arm_db() else { return };
    let client = db(&url).await;
    let domain = "scratch-dkim-off.example.invalid";
    let id = seed_domain(&client, domain).await;
    let _ = affinmail_server::security_keys::delete_all_dkim_keys_for_domain(domain);
    let app = app_with_domain_session(id, "aff_dom_dkim_off", domain);

    let (status, body) = call(&app, "GET", "/api/v1/domain/dkim", Some("aff_dom_dkim_off")).await;
    assert_eq!(status, StatusCode::OK, "state: {body}");
    assert_eq!(body["domain"], domain);
    assert_eq!(body["selector"], "affin");
    assert_eq!(body["enabled"], false);
    assert_eq!(body["verification"], "unsigned");
    assert!(body["dns_record"].is_null());
    assert_no_private_key(&body);

    wipe(&client, domain).await;
}

#[tokio::test]
async fn rotate_enables_and_installs_the_live_affin_key() {
    let Some(url) = arm_db() else { return };
    let client = db(&url).await;
    let domain = "scratch-dkim-on.example.invalid";
    let id = seed_domain(&client, domain).await;
    let _ = affinmail_server::security_keys::delete_all_dkim_keys_for_domain(domain);
    let app = app_with_domain_session(id, "aff_dom_dkim_on", domain);

    let (status, body) = call(
        &app,
        "POST",
        "/api/v1/domain/dkim/rotate",
        Some("aff_dom_dkim_on"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "rotate: {body}");
    assert_eq!(body["status"], "success");
    assert_eq!(body["enabled"], true);
    assert_eq!(body["selector"], "affin");
    assert_eq!(body["dns_host"], format!("affin._domainkey.{domain}"));

    let record = body["dns_record"].as_str().unwrap_or("");
    assert!(record.starts_with("v=DKIM1; k=rsa; p="), "record shape: {record}");

    // The live signer's key file exists and its public half matches the record.
    let pem = affinmail_server::security_keys::read_dkim_key_file(domain, "affin")
        .expect("affin key file written");
    assert!(!pem.trim().is_empty());
    let derived = affinmail_server::security_keys::public_key_from_pem(&pem);
    assert_eq!(body["public_key"], derived);
    assert!(record.contains(&derived));
    assert_no_private_key(&body);

    // The parallel `domains` row mirrors the same public key when available.
    if domains_table_exists(&client).await {
        let row = client
            .query_opt(
                "SELECT dkim_public_key FROM domains WHERE domain_name = $1",
                &[&domain],
            )
            .await
            .expect("domains row query");
        if let Some(r) = row {
            assert_eq!(r.get::<_, String>(0), derived);
        }
    }

    wipe(&client, domain).await;
}

#[tokio::test]
async fn rotate_replaces_the_live_key() {
    let Some(url) = arm_db() else { return };
    let client = db(&url).await;
    let domain = "scratch-dkim-rotate.example.invalid";
    let id = seed_domain(&client, domain).await;
    let _ = affinmail_server::security_keys::delete_all_dkim_keys_for_domain(domain);
    let app = app_with_domain_session(id, "aff_dom_dkim_rot", domain);

    let (s1, _) = call(&app, "POST", "/api/v1/domain/dkim/rotate", Some("aff_dom_dkim_rot")).await;
    assert_eq!(s1, StatusCode::OK);
    let first = affinmail_server::security_keys::read_dkim_key_file(domain, "affin")
        .expect("first affin key");

    let (s2, body) = call(&app, "POST", "/api/v1/domain/dkim/rotate", Some("aff_dom_dkim_rot")).await;
    assert_eq!(s2, StatusCode::OK, "second rotate: {body}");
    let second = affinmail_server::security_keys::read_dkim_key_file(domain, "affin")
        .expect("second affin key");

    assert_ne!(first, second, "rotate must install a new key at the affin path");
    assert_eq!(body["enabled"], true);

    wipe(&client, domain).await;
}

#[tokio::test]
async fn wrong_or_missing_session_is_rejected_and_domain_cannot_be_overridden() {
    let Some(url) = arm_db() else { return };
    let client = db(&url).await;
    let domain_a = "scratch-dkim-a.example.invalid";
    let domain_b = "scratch-dkim-b.example.invalid";
    let id_a = seed_domain(&client, domain_a).await;
    let id_b = seed_domain(&client, domain_b).await;
    let _ = affinmail_server::security_keys::delete_all_dkim_keys_for_domain(domain_a);
    let _ = affinmail_server::security_keys::delete_all_dkim_keys_for_domain(domain_b);
    let app = app_with_domain_session(id_a, "aff_dom_dkim_a", domain_a);

    // No session.
    let (status, _) = call(&app, "GET", "/api/v1/domain/dkim", None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = call(&app, "POST", "/api/v1/domain/dkim/rotate", None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Admin token is not a domain session.
    let (status, _) = call(
        &app,
        "GET",
        "/api/v1/domain/dkim",
        Some("aff_adm_secret_token_2026"),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Session A must never read domain B, even when B is passed as a query
    // parameter — the domain always comes from the session.
    let (status, body) = call(
        &app,
        "GET",
        &format!("/api/v1/domain/dkim?domain={domain_b}"),
        Some("aff_dom_dkim_a"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "state A: {body}");
    assert_eq!(body["domain"], domain_a);

    // Rotating with A's session installs A's key only.
    let (status, _) = call(
        &app,
        "POST",
        &format!("/api/v1/domain/dkim/rotate?domain={domain_b}"),
        Some("aff_dom_dkim_a"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(affinmail_server::security_keys::read_dkim_key_file(domain_a, "affin").is_ok());
    assert!(
        affinmail_server::security_keys::read_dkim_key_file(domain_b, "affin").is_err(),
        "rotate for A must not touch B"
    );

    wipe(&client, domain_a).await;
    wipe(&client, domain_b).await;
    let _ = id_b;
}

#[tokio::test]
async fn delete_removes_the_dkim_mirror_row() {
    let Some(url) = arm_db() else { return };
    let client = db(&url).await;
    let domain = "scratch-dkim-del.example.invalid";
    let id = seed_domain(&client, domain).await;
    affinmail_server::provision_db::upsert_domain_dkim(&client, domain, "affin", "cHVi", "cHJpdi")
        .await
        .expect("upsert mirror");
    let n: i64 = client
        .query_one("SELECT count(*) FROM domains WHERE domain_name = $1", &[&domain])
        .await
        .expect("count mirror")
        .get(0);
    assert_eq!(n, 1, "mirror row seeded");
    affinmail_server::provision_db::delete_domain_by_id(&client, id)
        .await
        .expect("delete domain");
    let n: i64 = client
        .query_one("SELECT count(*) FROM domains WHERE domain_name = $1", &[&domain])
        .await
        .expect("count mirror after delete")
        .get(0);
    assert_eq!(n, 0, "mirror row must not outlive its domain");
    let n: i64 = client
        .query_one("SELECT count(*) FROM mail_domains WHERE domain = $1", &[&domain])
        .await
        .expect("count mail_domains after delete")
        .get(0);
    assert_eq!(n, 0);
}
