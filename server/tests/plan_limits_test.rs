// P3 plan-limit enforcement integration tests.
//
// Mailbox creation must stop at the domain's plan limits in the :2083 domain
// panel API and the client self-service API, and the :2083 overview must
// report plan usage. Needs a PostgreSQL scratch database: set
// PLAN_LIMITS_TEST_DATABASE_URL (or P2_TEST_DATABASE_URL /
// JMAP_TEST_DATABASE_URL / SUSPENSION_TEST_DATABASE_URL). When none is set the
// tests skip — never point this at the live `affinmail` database. Each test
// creates throwaway domains and cleans them up.

use affinmail_server::{create_app, state::AppState, types::DomainSession};
use axum::{
    body::Body,
    http::{Request, StatusCode},
    Router,
};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tokio_postgres::{Client, NoTls};
use tower::ServiceExt;

const ADMIN: &str = "aff_adm_secret_token_2026";
const MB: i64 = 1_048_576;

fn test_db_url() -> Option<String> {
    for key in [
        "PLAN_LIMITS_TEST_DATABASE_URL",
        "P2_TEST_DATABASE_URL",
        "JMAP_TEST_DATABASE_URL",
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

/// Remove any leftovers, then insert a fresh limit-configured domain.
async fn seed_domain(client: &Client, domain: &str, max_mailboxes: i32, disk_quota_mb: i64) -> i32 {
    let _ = client
        .execute("DELETE FROM mail_domains WHERE domain = $1", &[&domain])
        .await;
    let row = client
        .query_one(
            "INSERT INTO mail_domains (domain, active, max_mailboxes, disk_quota_mb)
             VALUES ($1, TRUE, $2, $3) RETURNING id",
            &[&domain, &max_mailboxes, &disk_quota_mb],
        )
        .await
        .expect("seed domain");
    row.get(0)
}

async fn wipe(client: &Client, domain: &str) {
    let _ = client
        .execute("DELETE FROM mail_domains WHERE domain = $1", &[&domain])
        .await;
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
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(t) = token {
        builder = builder.header("Authorization", format!("Bearer {t}"));
    }
    let request = match body {
        Some(b) => builder
            .header("Content-Type", "application/json")
            .body(Body::from(serde_json::to_vec(&b).unwrap()))
            .unwrap(),
        None => builder.body(Body::empty()).unwrap(),
    };
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, value)
}

#[tokio::test]
async fn domain_endpoint_mailbox_limit_blocks_overage() {
    let Some(url) = arm_db() else { return };
    let client = db(&url).await;
    let domain = "scratch-p3-mb-limit.example.invalid";
    let id = seed_domain(&client, domain, 2, 102400).await;
    let app = app_with_domain_session(id, "aff_dom_p3_limit", domain);

    for addr in ["one", "two"] {
        let (status, body) = call(
            &app,
            "POST",
            "/api/v1/domain/mailboxes",
            Some("aff_dom_p3_limit"),
            Some(json!({ "email": format!("{addr}@{domain}"), "password": "password12" })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "create {addr} failed: {body}");
    }

    let (status, body) = call(
        &app,
        "POST",
        "/api/v1/domain/mailboxes",
        Some("aff_dom_p3_limit"),
        Some(json!({ "email": format!("three@{domain}"), "password": "password12" })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "over-limit create: {body}");
    assert_eq!(body["error"], "plan_limit");
    assert_eq!(body["limit"], "mailboxes");
    assert!(
        body["message"].as_str().unwrap_or("").contains("2"),
        "message should name the limit: {body}"
    );

    // Nothing was written for the rejected request.
    let (_, list) = call(
        &app,
        "GET",
        "/api/v1/domain/mailboxes",
        Some("aff_dom_p3_limit"),
        None,
    )
    .await;
    assert_eq!(list["mailboxes"].as_array().unwrap().len(), 2);

    wipe(&client, domain).await;
}

#[tokio::test]
async fn domain_endpoint_storage_limit_blocks_overage() {
    let Some(url) = arm_db() else { return };
    let client = db(&url).await;
    let domain = "scratch-p3-storage-limit.example.invalid";
    let id = seed_domain(&client, domain, 100, 10).await;
    let app = app_with_domain_session(id, "aff_dom_p3_storage", domain);

    let (status, body) = call(
        &app,
        "POST",
        "/api/v1/domain/mailboxes",
        Some("aff_dom_p3_storage"),
        Some(json!({ "email": format!("a@{domain}"), "password": "password12", "quota_mb": 8 })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "first create: {body}");

    let (status, body) = call(
        &app,
        "POST",
        "/api/v1/domain/mailboxes",
        Some("aff_dom_p3_storage"),
        Some(json!({ "email": format!("b@{domain}"), "password": "password12", "quota_mb": 8 })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "storage-over create: {body}");
    assert_eq!(body["error"], "plan_limit");
    assert_eq!(body["limit"], "storage");

    let (_, list) = call(
        &app,
        "GET",
        "/api/v1/domain/mailboxes",
        Some("aff_dom_p3_storage"),
        None,
    )
    .await;
    assert_eq!(list["mailboxes"].as_array().unwrap().len(), 1, "rejected create must not persist");

    wipe(&client, domain).await;
}

#[tokio::test]
async fn overview_reports_plan_usage() {
    let Some(url) = arm_db() else { return };
    let client = db(&url).await;
    let domain = "scratch-p3-overview.example.invalid";
    let id = seed_domain(&client, domain, 5, 100).await;
    let app = app_with_domain_session(id, "aff_dom_p3_overview", domain);

    let (status, body) = call(
        &app,
        "POST",
        "/api/v1/domain/mailboxes",
        Some("aff_dom_p3_overview"),
        Some(json!({ "email": format!("only@{domain}"), "password": "password12", "quota_mb": 20 })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create: {body}");

    let (status, body) = call(
        &app,
        "GET",
        "/api/v1/domain/overview",
        Some("aff_dom_p3_overview"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "overview: {body}");
    let usage = &body["plan_usage"];
    assert_eq!(usage["mailboxes_used"], 1);
    assert_eq!(usage["mailboxes_limit"], 5);
    assert_eq!(usage["storage_used_bytes"], 20 * MB);
    assert_eq!(usage["storage_limit_bytes"], 100 * MB);
    // Existing fields untouched.
    assert_eq!(body["mailboxes"], 1);

    wipe(&client, domain).await;
}

#[tokio::test]
async fn client_api_enforces_mailbox_limit() {
    let Some(url) = arm_db() else { return };
    let client = db(&url).await;
    let domain = "scratch-p3-client-limit.example.invalid";
    let _id = seed_domain(&client, domain, 1, 102400).await;
    let app = create_app(AppState::new_for_tests());

    let (status, body) = call(
        &app,
        "POST",
        &format!("/api/v1/client/domains/{domain}/mailboxes"),
        Some(ADMIN),
        Some(json!({ "email": format!("a@{domain}"), "password": "Password12!", "quota_mb": 100 })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "first client create: {body}");

    let (status, body) = call(
        &app,
        "POST",
        &format!("/api/v1/client/domains/{domain}/mailboxes"),
        Some(ADMIN),
        Some(json!({ "email": format!("b@{domain}"), "password": "Password12!", "quota_mb": 100 })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "over-limit client create: {body}");
    assert_eq!(body["error"], "plan_limit");
    assert_eq!(body["limit"], "mailboxes");

    wipe(&client, domain).await;
}

#[tokio::test]
async fn domain_endpoint_requires_domain_tier() {
    // No database needed: the handler rejects before any query runs.
    let app = create_app(AppState::new_for_tests());
    let body = json!({ "email": "x@no-auth.example.invalid", "password": "password12" });

    let (status, _) = call(&app, "POST", "/api/v1/domain/mailboxes", None, Some(body.clone())).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // The admin token passes the guard but is NOT a domain session.
    let (status, _) = call(&app, "POST", "/api/v1/domain/mailboxes", Some(ADMIN), Some(body)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}
