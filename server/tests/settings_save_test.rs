use affinmail_server::{create_app, state::AppState};
use axum::{body::Body, http::{Request, StatusCode}, Router};
use http_body_util::BodyExt;
use serde_json::Value;
use tower::ServiceExt;

async fn call(
    app: &Router,
    method: &str,
    uri: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let builder = Request::builder()
        .method(method)
        .uri(uri)
        .header("Authorization", "Bearer aff_adm_secret_token_2026");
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
async fn catch_all_save_with_email_payload() {
    let app = create_app(AppState::new_for_tests());
    let (status, body) = call(
        &app,
        "PUT",
        "/api/v1/domains/dom_1/catch-all",
        Some(serde_json::json!({ "email": "catch@example.com" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(
        body["catchAllAddress"],
        serde_json::json!("catch@example.com"),
        "catchAllAddress should equal the sent email"
    );
}

#[tokio::test]
async fn catch_all_save_with_mailbox_id_payload() {
    let app = create_app(AppState::new_for_tests());
    let (status, body) = call(
        &app,
        "PUT",
        "/api/v1/domains/dom_1/catch-all",
        Some(serde_json::json!({ "mailbox_id": "mb_1" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(
        body["catchAllAddress"],
        serde_json::json!("mb_1"),
        "catchAllAddress should equal the sent mailbox_id (serde alias maps email->mailbox_id)"
    );
}

#[tokio::test]
async fn send_limits_put_and_get() {
    let app = create_app(AppState::new_for_tests());
    let (status, body) = call(
        &app,
        "PUT",
        "/api/v1/domains/dom_1/send-limits",
        Some(serde_json::json!({
            "hourly_rate_limit": 300,
            "daily_limit": 2000,
            "on_limit": "reject"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(body["hourlyRateLimit"], serde_json::json!(300));
    assert_eq!(body["dailyLimit"], serde_json::json!(2000));
    assert_eq!(body["onLimit"], serde_json::json!("reject"));

    let (_, get_body) = call(&app, "GET", "/api/v1/domains/dom_1/send-limits", None).await;
    assert_eq!(get_body["hourlyRateLimit"], serde_json::json!(300));
    assert_eq!(get_body["dailyLimit"], serde_json::json!(2000));
    assert_eq!(get_body["onLimit"], serde_json::json!("reject"));
}

#[tokio::test]
async fn send_limits_invalid_on_limit() {
    let app = create_app(AppState::new_for_tests());
    let (status, _) = call(
        &app,
        "PUT",
        "/api/v1/domains/dom_1/send-limits",
        Some(serde_json::json!({ "on_limit": "invalid" })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "body should reject unknown on_limit value");
}

#[tokio::test]
async fn mailbox_quota_accepts_camelcase_payload() {
    let app = create_app(AppState::new_for_tests());
    let (status, body) = call(
        &app,
        "PATCH",
        "/api/v1/mailboxes/mb_1/quota",
        Some(serde_json::json!({ "quotaLimitMb": 2048 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(body["mailbox"]["quota_limit_mb"], serde_json::json!(2048));
}

#[tokio::test]
async fn mailbox_status_accepts_status_string() {
    let app = create_app(AppState::new_for_tests());
    let (status, body) = call(
        &app,
        "PUT",
        "/api/v1/mailboxes/mb_1/status",
        Some(serde_json::json!({ "status": "suspended" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(body["mailbox"]["is_active"], serde_json::json!(false));

    let (status, body) = call(
        &app,
        "PUT",
        "/api/v1/mailboxes/mb_1/status",
        Some(serde_json::json!({ "status": "active" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(body["mailbox"]["is_active"], serde_json::json!(true));

    let (status, _) = call(
        &app,
        "PUT",
        "/api/v1/mailboxes/mb_1/status",
        Some(serde_json::json!({ "status": "bogus" })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn mailbox_create_accepts_email_without_domain_name() {
    let app = create_app(AppState::new_for_tests());
    let (status, body) = call(
        &app,
        "POST",
        "/api/v1/mailboxes",
        Some(serde_json::json!({
            "email": "newuser@affinmail.local",
            "password": "initial_password",
            "quotaLimitMb": 1024
        })),
    )
    .await;
    assert_eq!(
        status, StatusCode::CREATED, "body: {body}"
    );
    assert_eq!(
        body["mailbox"]["domain_name"],
        serde_json::json!("affinmail.local"),
        "domain_name derived from email when not provided"
    );
    assert_eq!(
        body["mailbox"]["email"],
        serde_json::json!("newuser@affinmail.local")
    );
    assert_eq!(
        body["mailbox"]["quota_limit_mb"],
        serde_json::json!(1024)
    );
}

#[tokio::test]
async fn mailbox_password_accepts_id_payload() {
    let app = create_app(AppState::new_for_tests());
    let (status, body) = call(
        &app,
        "PUT",
        "/api/v1/mailboxes/mb_1/password",
        Some(serde_json::json!({ "password": "new_secure_password" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(
        body["mailbox"]["email"],
        serde_json::json!("alex.mercer@affinmail.local")
    );
}

