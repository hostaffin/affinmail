// I-1 integration test: owner→webmail passwordless SSO, end to end through the
// real HTTP routes.
//
// Flow exercised:
//   1. seed a throwaway domain + mailbox (vault-encrypted password) in a scratch DB
//   2. register a one-time sso token (as mailbox_sso does) and call
//      /api/v1/auth/sso-exchange → get the aff_cli_ session token
//   3. use that token as the Basic-auth password on /jmap/session
//   4. assert 200 (passwordless) and that a wrong mailbox is rejected
//
// No live IMAP/SMTP is touched: the passwordless path resolves the vault
// password server-side but /jmap/session only checks mailbox existence, not a
// Dovecot login. Requires SSO_PASSWORDLESS_TEST_DATABASE_URL to a scratch DB.
//
// F7 is asserted: the exchange never returns the password.

use affinmail_server::{create_app, state::AppState};
use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use base64::Engine;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

fn scratch_url() -> Option<String> {
    let url = std::env::var("SSO_PASSWORDLESS_TEST_DATABASE_URL").ok()?;
    if url.trim().is_empty() {
        None
    } else {
        Some(url)
    }
}

fn basic(email: &str, password: &str) -> String {
    let b = format!("{email}:{password}");
    format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode(b.as_bytes())
    )
}

async fn call(
    app: &axum::Router,
    method: &str,
    uri: &str,
    auth: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(a) = auth {
        builder = builder.header("Authorization", a);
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
async fn owner_to_webmail_passwordless_sso_signs_in() {
    let Some(url) = scratch_url() else {
        eprintln!("skipping: SSO_PASSWORDLESS_TEST_DATABASE_URL not set");
        return;
    };

    // Test-only vault key + scratch DB wiring for the server process.
    let test_key = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";
    std::env::set_var("VAULT_KEY", test_key);
    std::env::set_var("DATABASE_URL", &url);

    let (client, connection) = tokio_postgres::connect(&url, tokio_postgres::NoTls)
        .await
        .expect("scratch db connect");
    tokio::spawn(async move {
        let _ = connection.await;
    });

    let domain = "sso-e2e-throwaway.local";
    let email = "throwaway@sso-e2e-throwaway.local";
    let password = "ThrowawayPass123!";

    // Clean any prior run.
    let _ = client
        .execute("DELETE FROM mail_users WHERE email = $1", &[&email])
        .await;
    let _ = client
        .execute("DELETE FROM mail_domains WHERE domain = $1", &[&domain])
        .await;

    let dom_row = client
        .query_one(
            "INSERT INTO mail_domains (domain) VALUES ($1) RETURNING id",
            &[&domain],
        )
        .await
        .expect("insert domain");
    let domain_id: i32 = dom_row.get(0);

    let key = affinmail_server::provision_db::vault_key_from_env().expect("key");
    let blob = affinmail_server::routes::import_mail::encrypt_with_key(&key, password).unwrap();
    let hash = affinmail_server::provision_db::hash_password(password).unwrap();
    client
        .execute(
            "INSERT INTO mail_users (domain_id, email, password, quota_mb, secret_vault)
             VALUES ($1, $2, $3, 1024, $4)",
            &[&domain_id, &email, &hash, &blob],
        )
        .await
        .expect("insert mailbox");

    // Build the app with a live domain session and a registered one-time SSO token
    // (exactly what mailbox_sso mints).
    let state = AppState::new_for_tests();
    let token = format!("sso_{}", uuid::Uuid::new_v4().simple());
    state.sso_tokens.write().unwrap().insert(
        token.clone(),
        (
            format!("mb_shared"),
            email.to_string(),
            chrono::Utc::now().timestamp() + 300,
        ),
    );
    let app = create_app(state.clone());

    // Owner→webmail exchange.
    let (status, exchanged) = call(
        &app,
        "POST",
        "/api/v1/auth/sso-exchange",
        None,
        Some(json!({ "token": token })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "exchange failed: {exchanged}");
    // F7: no password is ever returned.
    assert!(exchanged["data"].get("password").is_none());
    assert_eq!(exchanged["data"]["password_available"], false);
    let session_token = exchanged["session_token"].as_str().unwrap().to_string();
    assert!(session_token.starts_with("aff_cli_"));
    assert_eq!(exchanged["data"]["email"], email);

    // Passwordless JMAP sign-in with the session token as the Basic password.
    let (status, session) = call(
        &app,
        "GET",
        "/jmap/session",
        Some(&basic(&email, &session_token)),
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "passwordless /jmap/session failed: {session}"
    );
    assert_eq!(session["username"], email);

    // Wrong mailbox with that token must be rejected (no privilege climb).
    let (status, _) = call(
        &app,
        "GET",
        "/jmap/session",
        Some(&basic("other@sso-e2e-throwaway.local", &session_token)),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // An unrelated / bogus aff_cli_ token is rejected.
    let (status, _) = call(
        &app,
        "GET",
        "/jmap/session",
        Some(&basic(&email, "aff_cli_doesnotexist")),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Cleanup the throwaway rows.
    let _ = client
        .execute("DELETE FROM mail_users WHERE email = $1", &[&email])
        .await;
    let _ = client
        .execute("DELETE FROM mail_domains WHERE domain = $1", &[&domain])
        .await;
}
