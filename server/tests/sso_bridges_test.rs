// P1 downward SSO bridge tests:
//   1. :2087 admin -> :2083 domain panel as the domain owner
//   2. :2083 owner  -> webmail as the mailbox
//
// These run against the in-memory seed state (no database needed): the
// domain "affinmail.local" and mailbox "mb_1" come from AppState::new_for_tests().
// Tokens are one-time, 5-minute, and mintable only from the tier above.

use affinmail_server::{
    create_app,
    state::AppState,
    types::DomainSession,
};
use axum::{
    body::Body,
    http::{Request, StatusCode},
    Router,
};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

const ADMIN: &str = "aff_adm_secret_token_2026";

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

/// Convenience wrapper that forwards an optional security-token header
/// alongside the Bearer token, as the live-session guard requires.
async fn call_sec(
    app: &Router,
    method: &str,
    uri: &str,
    token: Option<&str>,
    sec_token: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(t) = token {
        builder = builder.header("Authorization", format!("Bearer {t}"));
    }
    if let Some(s) = sec_token {
        builder = builder.header("x-affinmail-security-token", s);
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
async fn domain_sso_mint_requires_admin_tier() {
    let app = create_app(AppState::new_for_tests());

    // No credentials at all.
    let (status, _) = call(
        &app,
        "POST",
        "/api/v1/auth/sso-domain-token",
        None,
        Some(json!({ "domain": "affinmail.local" })),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // A domain-owner session is a LOWER tier and must not mint domain SSO.
    let state = AppState::new_for_tests();
    seed_domain_session(&state, "aff_dom_lower", "affinmail.local", "owner@affinmail.local");
    let lower_app = create_app(state);
    let (status, _) = call(
        &lower_app,
        "POST",
        "/api/v1/auth/sso-domain-token",
        Some("aff_dom_lower"),
        Some(json!({ "domain": "affinmail.local" })),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Missing and unknown domains.
    let (status, _) = call(
        &app,
        "POST",
        "/api/v1/auth/sso-domain-token",
        Some(ADMIN),
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, _) = call(
        &app,
        "POST",
        "/api/v1/auth/sso-domain-token",
        Some(ADMIN),
        Some(json!({ "domain": "does-not-exist.invalid" })),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn admin_to_domain_panel_then_owner_to_webmail() {
    let state = AppState::new_for_tests();
    let app = create_app(state.clone());

    // Hop 1: admin mints a domain-owner token.
    let (status, minted) = call(
        &app,
        "POST",
        "/api/v1/auth/sso-domain-token",
        Some(ADMIN),
        Some(json!({ "domain": "affinmail.local" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "mint failed: {minted}");
    assert_eq!(minted["expires_in"], 300);
    assert!(minted["token"].as_str().unwrap().starts_with("dsso_"));
    let domain_token = minted["token"].as_str().unwrap().to_string();

    // The :2083 panel exchanges it for a domain session (public endpoint).
    let (status, exchanged) = call(
        &app,
        "POST",
        "/api/v1/auth/sso-domain-exchange",
        None,
        Some(json!({ "token": domain_token })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "exchange failed: {exchanged}");
    assert_eq!(exchanged["impersonated"], true);
    assert_eq!(exchanged["domain"], "affinmail.local");
    let domain_session = exchanged["token"].as_str().unwrap().to_string();
    let domain_sec = exchanged["security_token"].as_str().unwrap().to_string();
    assert!(domain_session.starts_with("aff_dom_"));
    assert_eq!(
        exchanged["email"], "owner@affinmail.local",
        "owner identity should land in the panel"
    );

    // One-time: the same domain token cannot be replayed.
    let (status, _) = call(
        &app,
        "POST",
        "/api/v1/auth/sso-domain-exchange",
        None,
        Some(json!({ "token": domain_token })),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Hop 2: the owner session mints a mailbox SSO token. Live sessions must
    // also present their bound security token (WHM cpsess-style).
    let (status, mailbox_minted) = call_sec(
        &app,
        "POST",
        "/api/v1/domain/mailboxes/mb_1/sso",
        Some(&domain_session),
        Some(&domain_sec),
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "mailbox mint failed: {mailbox_minted}");
    assert_eq!(mailbox_minted["expires_in"], 300);
    let mailbox_token = mailbox_minted["token"].as_str().unwrap().to_string();

    // Webmail exchanges it for the mailbox credential.
    let (status, webmail) = call(
        &app,
        "POST",
        "/api/v1/auth/sso-exchange",
        None,
        Some(json!({ "token": mailbox_token })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "webmail exchange failed: {webmail}");
    assert_eq!(webmail["data"]["email"], "alex.mercer@affinmail.local");
    // F7: no password is ever returned; only a scoped session token is.
    assert_eq!(webmail["data"]["password_available"], false);
    assert!(webmail["data"].get("password").is_none());
    // I-1: the returned aff_cli_ session token is registered for passwordless
    // JMAP auth, scoped to that mailbox.
    let session_token = webmail["session_token"].as_str().unwrap().to_string();
    assert!(session_token.starts_with("aff_cli_"));
    let reg = state.sso_sessions.read().unwrap().get(&session_token).cloned();
    assert_eq!(
        reg.map(|(e, _)| e).as_deref(),
        Some("alex.mercer@affinmail.local")
    );

    // One-time: the mailbox token cannot be replayed.
    let (status, _) = call(
        &app,
        "POST",
        "/api/v1/auth/sso-exchange",
        None,
        Some(json!({ "token": mailbox_token })),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn mailbox_sso_mint_requires_owner_session_and_own_domain() {
    let app = create_app(AppState::new_for_tests());

    // Admin token is the tier ABOVE; it must not mint mailbox SSO directly.
    let (status, _) = call(
        &app,
        "POST",
        "/api/v1/domain/mailboxes/mb_1/sso",
        Some(ADMIN),
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // No credentials.
    let (status, _) = call(
        &app,
        "POST",
        "/api/v1/domain/mailboxes/mb_1/sso",
        None,
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Owner of another domain gets a 404 for this mailbox.
    let state = AppState::new_for_tests();
    seed_domain_session(&state, "aff_dom_other", "other.example", "owner@other.example");
    let other_app = create_app(state);
    let (status, _) = call(
        &other_app,
        "POST",
        "/api/v1/domain/mailboxes/mb_1/sso",
        Some("aff_dom_other"),
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Unknown mailbox in the caller's own domain.
    let state = AppState::new_for_tests();
    seed_domain_session(&state, "aff_dom_ok", "affinmail.local", "owner@affinmail.local");
    let own_app = create_app(state);
    let (status, _) = call(
        &own_app,
        "POST",
        "/api/v1/domain/mailboxes/mb_999/sso",
        Some("aff_dom_ok"),
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn expired_and_malformed_tokens_rejected() {
    let state = AppState::new_for_tests();
    let now = chrono::Utc::now().timestamp();
    state.domain_sso_tokens.write().unwrap().insert(
        "dsso_expired".to_string(),
        (
            0,
            "affinmail.local".to_string(),
            "owner@affinmail.local".to_string(),
            now - 1,
        ),
    );
    state.sso_tokens.write().unwrap().insert(
        "sso_expired".to_string(),
        (
            "mb_1".to_string(),
            "alex.mercer@affinmail.local".to_string(),
            now - 1,
        ),
    );
    let app = create_app(state);

    let (status, _) = call(
        &app,
        "POST",
        "/api/v1/auth/sso-domain-exchange",
        None,
        Some(json!({ "token": "dsso_expired" })),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, _) = call(
        &app,
        "POST",
        "/api/v1/auth/sso-exchange",
        None,
        Some(json!({ "token": "sso_expired" })),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Missing token = bad request; unknown token = unauthorized.
    let (status, _) = call(
        &app,
        "POST",
        "/api/v1/auth/sso-domain-exchange",
        None,
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, _) = call(
        &app,
        "POST",
        "/api/v1/auth/sso-domain-exchange",
        None,
        Some(json!({ "token": "not-a-token" })),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

/// I-2: a :2083 domain-panel session past its expiry is rejected; a fresh one
/// still works.
#[tokio::test]
async fn expired_domain_session_rejected_live_one_accepted() {
    let state = AppState::new_for_tests();
    state.domain_sessions.write().unwrap().insert(
        "aff_dom_expired".to_string(),
        DomainSession {
            token: "aff_dom_expired".to_string(),
            domain_id: 0,
            domain: "affinmail.local".to_string(),
            email: "owner@affinmail.local".to_string(),
            created_at: chrono::Utc::now().to_rfc3339(),
            expires_at: chrono::Utc::now().timestamp() - 1,
            security_token: String::new(),
        },
    );
    seed_domain_session(&state, "aff_dom_live", "affinmail.local", "owner@affinmail.local");
    let app = create_app(state);

    let (status, _) = call(
        &app,
        "POST",
        "/api/v1/domain/mailboxes/mb_1/sso",
        Some("aff_dom_expired"),
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "expired session must be rejected");

    let (status, _) = call(
        &app,
        "POST",
        "/api/v1/domain/mailboxes/mb_1/sso",
        Some("aff_dom_live"),
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "fresh session must still work");
}