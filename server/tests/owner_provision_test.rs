// P2 owner-provisioning integration tests.
//
// Creating a domain (admin API or provisioning API) must also create the
// :2083 domain owner and return a one-time credential. These tests need a
// PostgreSQL scratch database: set P2_TEST_DATABASE_URL (or
// JMAP_TEST_DATABASE_URL / SUSPENSION_TEST_DATABASE_URL). When none is set the
// tests skip, like the other DB-backed suites — never point this at the live
// `affinmail` database. Each test creates throwaway domains and cleans them up.

use affinmail_server::{create_app, state::AppState, types::DomainSession};
use axum::{
    body::Body,
    http::{Request, StatusCode},
    Router,
};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

const ADMIN: &str = "aff_adm_secret_token_2026";

fn test_db_url() -> Option<String> {
    for key in [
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

async fn wipe(url: &str, domain: &str) {
    let Ok((client, connection)) = tokio_postgres::connect(url, tokio_postgres::NoTls).await else {
        return;
    };
    tokio::spawn(async move {
        let _ = connection.await;
    });
    let _ = client
        .execute(
            "DELETE FROM domain_owners WHERE domain_id IN (SELECT id FROM mail_domains WHERE domain = $1)",
            &[&domain],
        )
        .await;
    let _ = client
        .execute("DELETE FROM mail_domains WHERE domain = $1", &[&domain])
        .await;
}

fn assert_generated_password_shape(pw: &str) {
    assert!(pw.len() >= 16, "temp password too short: {pw}");
    assert!(pw.chars().any(|c| c.is_ascii_lowercase()), "no lowercase: {pw}");
    assert!(pw.chars().any(|c| c.is_ascii_uppercase()), "no uppercase: {pw}");
    assert!(pw.chars().any(|c| c.is_ascii_digit()), "no digit: {pw}");
    assert!(pw.chars().any(|c| !c.is_ascii_alphanumeric()), "no symbol: {pw}");
}

fn seed_domain_session(state: &AppState, token: &str, domain: &str, email: &str) {
    state.domain_sessions.write().unwrap().insert(
        token.to_string(),
        DomainSession {
            token: token.to_string(),
            domain_id: 0,
            domain: domain.to_string(),
            email: email.to_string(),
            created_at: chrono::Utc::now().to_rfc3339(),
            expires_at: chrono::Utc::now().timestamp() + affinmail_server::types::DOMAIN_SESSION_TTL_SECS,
            security_token: String::new(),
        },
    );
}

#[tokio::test]
async fn admin_create_domain_provisions_owner_and_login_works() {
    let Some(url) = arm_db() else {
        return;
    };
    let app = create_app(AppState::new_for_tests());
    let domain = "scratch-p2-admin.example.invalid";
    wipe(&url, domain).await;

    // No owner fields: email defaults to owner@<domain>, password is generated.
    let (status, body) = call(
        &app,
        "POST",
        "/api/v1/domains",
        Some(ADMIN),
        Some(json!({ "name": domain })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create failed: {body}");
    let email = body["owner_login"]["email"]
        .as_str()
        .expect("owner_login.email missing")
        .to_string();
    let temp = body["owner_login"]["temporary_password"]
        .as_str()
        .expect("temporary_password missing")
        .to_string();
    assert_eq!(email, format!("owner@{domain}"));
    assert_generated_password_shape(&temp);
    assert_eq!(body["owner_exists"], json!(false));

    // The :2083 owner panel login accepts the returned credential.
    let (status, login) = call(
        &app,
        "POST",
        "/api/v1/domain/login",
        None,
        Some(json!({ "email": email, "password": temp })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "owner login failed: {login}");
    assert!(login["token"].as_str().unwrap().starts_with("aff_dom_"));
    assert_eq!(login["domain"], domain);

    // The credential is never returned again by any GET.
    let id = body["domain"]["id"].as_str().unwrap().to_string();
    let (status, got) = call(
        &app,
        "GET",
        &format!("/api/v1/domains/{id}"),
        Some(ADMIN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(got.get("owner_login").is_none(), "GET leaked owner_login");
    assert!(
        !serde_json::to_string(&got).unwrap().contains(&temp),
        "GET leaked the temporary password"
    );
    let (_, list) = call(&app, "GET", "/api/v1/domains", Some(ADMIN), None).await;
    assert!(
        !serde_json::to_string(&list).unwrap().contains(&temp),
        "domain list leaked the temporary password"
    );

    // A second create for the same domain must not overwrite the owner.
    let (status, _) = call(
        &app,
        "POST",
        "/api/v1/domains",
        Some(ADMIN),
        Some(json!({ "name": domain, "owner_password": "DifferentPass123" })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, again) = call(
        &app,
        "POST",
        "/api/v1/domain/login",
        None,
        Some(json!({ "email": email, "password": temp })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "original credential must survive: {again}");

    wipe(&url, domain).await;
}

#[tokio::test]
async fn admin_owner_reset_endpoint_generates_credential() {
    let Some(url) = arm_db() else {
        return;
    };
    let app = create_app(AppState::new_for_tests());
    let domain = "scratch-p2-reset.example.invalid";
    wipe(&url, domain).await;

    let (status, body) = call(
        &app,
        "POST",
        "/api/v1/domains",
        Some(ADMIN),
        Some(json!({ "name": domain })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create failed: {body}");
    let id = body["domain"]["id"].as_str().unwrap().to_string();
    let first = body["owner_login"]["temporary_password"]
        .as_str()
        .unwrap()
        .to_string();

    // Reset with no email/password: default email + a fresh generated password.
    let (status, reset) = call(
        &app,
        "POST",
        &format!("/api/v1/domains/{id}/owner"),
        Some(ADMIN),
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "reset failed: {reset}");
    let email = reset["owner_login"]["email"].as_str().unwrap().to_string();
    let pw = reset["owner_login"]["temporary_password"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(email, format!("owner@{domain}"));
    assert_ne!(pw, first, "reset should issue a new password");

    let (status, login) = call(
        &app,
        "POST",
        "/api/v1/domain/login",
        None,
        Some(json!({ "email": email, "password": pw })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "login after reset failed: {login}");

    // The old password is no longer valid.
    let (status, _) = call(
        &app,
        "POST",
        "/api/v1/domain/login",
        None,
        Some(json!({ "email": email, "password": first })),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    wipe(&url, domain).await;
}

#[tokio::test]
async fn provision_create_account_provisions_owner() {
    let Some(url) = arm_db() else {
        return;
    };
    let app = create_app(AppState::new_for_tests());
    let domain = "scratch-p2-acct.example.invalid";
    let admin_email = "admin@scratch-p2-acct.example.invalid";
    wipe(&url, domain).await;

    let (status, body) = call(
        &app,
        "POST",
        "/api/v1/provision/accounts",
        Some(ADMIN),
        Some(json!({
            "company_name": "P2 Test Co",
            "admin_email": admin_email,
            "plan": "professional",
            "domain": domain,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create_account failed: {body}");
    let email = body["owner_login"]["email"]
        .as_str()
        .expect("owner_login.email missing")
        .to_string();
    let temp = body["owner_login"]["temporary_password"]
        .as_str()
        .expect("temporary_password missing")
        .to_string();
    assert_eq!(email, admin_email);
    assert_generated_password_shape(&temp);

    let (status, login) = call(
        &app,
        "POST",
        "/api/v1/domain/login",
        None,
        Some(json!({ "email": email, "password": temp })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "owner login failed: {login}");
    assert_eq!(login["domain"], domain);

    // No later GET returns the credential.
    let (_, list) = call(&app, "GET", "/api/v1/domains", Some(ADMIN), None).await;
    assert!(!serde_json::to_string(&list).unwrap().contains(&temp));

    wipe(&url, domain).await;
}

#[tokio::test]
async fn owner_endpoints_require_admin_tier() {
    // No database needed: the auth guard rejects before any handler runs.
    let app = create_app(AppState::new_for_tests());

    // No credentials at all.
    let (status, _) = call(
        &app,
        "POST",
        "/api/v1/domains",
        None,
        Some(json!({ "name": "no-auth.example.invalid" })),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, _) = call(
        &app,
        "POST",
        "/api/v1/domains/dom_1/owner",
        None,
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // A domain-owner session is a LOWER tier: it must not reach admin routes.
    let state = AppState::new_for_tests();
    seed_domain_session(&state, "aff_dom_lower", "affinmail.local", "owner@affinmail.local");
    let lower = create_app(state);
    let (status, _) = call(
        &lower,
        "POST",
        "/api/v1/domains/dom_1/owner",
        Some("aff_dom_lower"),
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, _) = call(
        &lower,
        "POST",
        "/api/v1/domains",
        Some("aff_dom_lower"),
        Some(json!({ "name": "no-auth.example.invalid" })),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}
