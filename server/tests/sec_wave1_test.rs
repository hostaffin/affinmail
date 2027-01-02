// Sec wave 1 regression tests: F1 login throttle, F3 admin session expiry,
// F5 CORS allowlist, F7 no password in SSO exchange, F8 minimal health.

use affinmail_server::{create_app, state::AppState, types::AdminSession};
use axum::{
    body::Body,
    http::{Request, StatusCode},
    Router,
};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

async fn call(
    app: &Router,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
    origin: Option<&str>,
) -> (StatusCode, Value, Option<String>) {
    let mut builder = Request::builder().method("POST").uri(uri);
    if let Some(t) = token {
        builder = builder.header("Authorization", format!("Bearer {t}"));
    }
    if let Some(o) = origin {
        builder = builder.header("Origin", o);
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
    let allow_origin = response
        .headers()
        .get("access-control-allow-origin")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, value, allow_origin)
}

async fn get(app: &Router, uri: &str, token: Option<&str>) -> StatusCode {
    let mut builder = Request::builder().method("GET").uri(uri);
    if let Some(t) = token {
        builder = builder.header("Authorization", format!("Bearer {t}"));
    }
    let response = app
        .clone()
        .oneshot(builder.body(Body::empty()).unwrap())
        .await
        .unwrap();
    response.status()
}

async fn get_origin(app: &Router, uri: &str, origin: &str) -> Option<String> {
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(uri)
                .header("Origin", origin)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    response
        .headers()
        .get("access-control-allow-origin")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string())
}

/// F1: repeated wrong panel logins must be throttled and then locked out.
#[tokio::test]
async fn panel_login_lockout_after_repeated_failures() {
    let app = create_app(AppState::new_for_tests());
    let mut got_throttled = false;
    for i in 1..=20 {
        let (status, _, _) = call(
            &app,
            "/api/v1/auth/login",
            None,
            Some(json!({ "username": "admin", "password": "wrong-password" })),
            None,
        )
        .await;
        if status == StatusCode::TOO_MANY_REQUESTS {
            got_throttled = true;
            assert!(i > 1, "first attempt should not be throttled");
        }
    }
    assert!(
        got_throttled,
        "20 wrong panel logins were never throttled/locked"
    );
}

/// F3: an admin session whose server-side expiry has passed is rejected 401.
#[tokio::test]
async fn expired_admin_session_rejected() {
    let state = AppState::new_for_tests();
    state.admin_sessions.write().unwrap().insert(
        "aff_adm_expired_test".to_string(),
        AdminSession { id: String::new(),
            token: "aff_adm_expired_test".to_string(),
            username: "admin".to_string(),
            ip: "127.0.0.1".to_string(),
            created_at: chrono::Utc::now().to_rfc3339(),
            expires_at: chrono::Utc::now().timestamp() - 1,
            security_token: String::new(),
        },
    );
    let app = create_app(state);
    let status = get(&app, "/api/v1/provision/plans", Some("aff_adm_expired_test")).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

/// F3: a live (non-expired) session still passes the guard.
#[tokio::test]
async fn live_admin_session_accepted() {
    let state = AppState::new_for_tests();
    state.admin_sessions.write().unwrap().insert(
        "aff_adm_live_test".to_string(),
        AdminSession { id: String::new(),
            token: "aff_adm_live_test".to_string(),
            username: "admin".to_string(),
            ip: "127.0.0.1".to_string(),
            created_at: chrono::Utc::now().to_rfc3339(),
            expires_at: chrono::Utc::now().timestamp() + 3600,
            security_token: String::new(),
        },
    );
    let app = create_app(state);
    let status = get(&app, "/api/v1/provision/plans", Some("aff_adm_live_test")).await;
    assert_eq!(status, StatusCode::OK);
}

/// F5: only the explicit allowlist is reflected; no wildcard.
#[tokio::test]
async fn cors_reflects_only_allowlisted_origins() {
    let app = create_app(AppState::new_for_tests());
    let allowed =
        get_origin(&app, "/api/v1/health", "https://affinmail.hostaffin.com:2087").await;
    assert_eq!(
        allowed.as_deref(),
        Some("https://affinmail.hostaffin.com:2087")
    );

    let evil = get_origin(&app, "/api/v1/health", "https://evil.example").await;
    assert_eq!(evil, None, "non-allowlisted origin was reflected: {evil:?}");
    assert_ne!(evil.as_deref(), Some("*"), "wildcard CORS is back");
}

/// F7: the SSO exchange must not leak the plaintext mailbox password.
#[tokio::test]
async fn sso_exchange_returns_no_password() {
    let state = AppState::new_for_tests();
    state.sso_tokens.write().unwrap().insert(
        "sso_test_token".to_string(),
        (
            "mb_1".to_string(),
            "alex.mercer@affinmail.local".to_string(),
            chrono::Utc::now().timestamp() + 300,
        ),
    );
    let app = create_app(state);
    let (status, body, _) = call(
        &app,
        "/api/v1/auth/sso-exchange",
        None,
        Some(json!({ "token": "sso_test_token" })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "exchange failed: {body}");
    assert!(
        body["data"].get("password").is_none(),
        "password field still present: {body}"
    );
    assert_eq!(body["data"]["password_available"], false);
    assert!(body["session_token"]
        .as_str()
        .unwrap()
        .starts_with("aff_cli_"));
}

/// F8: public health returns only {"status":"ok"}.
#[tokio::test]
async fn health_is_minimal() {
    let app = create_app(AppState::new_for_tests());
    let response = app
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/v1/health")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(body, json!({ "status": "ok" }));
}
