// Regression test for F1: Quota/get must not panic/crash on int4 quota_mb.
//
// Needs a PostgreSQL scratch database: set JMAP_TEST_DATABASE_URL (never the
// live `affinmail` DB). The test creates a throwaway mailbox row with an int4
// quota_mb, calls Quota/get via dispatch_mail, and asserts a well-formed
// response. Skips when the env var is unset.

use affinmail_server::jmap::dispatch_mail;
use serde_json::{json, Value};
use tokio_postgres::NoTls;

async fn test_client() -> Option<tokio_postgres::Client> {
    let url = std::env::var("JMAP_TEST_DATABASE_URL").ok()?;
    if url.trim().is_empty() {
        return None;
    }
    let (client, connection) = tokio_postgres::connect(&url, NoTls).await.ok()?;
    tokio::spawn(async move {
        let _ = connection.await;
    });
    Some(client)
}

async fn seed_quota_account(client: &tokio_postgres::Client, email: &str, quota_mb: i32) {
    let _ = client
        .execute("DELETE FROM mail_users WHERE email = $1", &[&email])
        .await;
    let _ = client
        .execute(
            "INSERT INTO mail_users (domain_id, email, password, quota_mb, secret_vault, active)
             VALUES (1, $1, 'secret-hash', $2, NULL, TRUE)",
            &[&email, &quota_mb],
        )
        .await;
}

async fn wipe(client: &tokio_postgres::Client, email: &str) {
    let _ = client
        .execute("DELETE FROM mail_users WHERE email = $1", &[&email])
        .await;
}

#[tokio::test]
async fn quota_get_returns_well_formed_response() {
    let Some(client) = test_client().await else {
        return;
    };
    let email = "jmap-quota-regression@example.invalid";
    seed_quota_account(&client, email, 1024).await;

    let result = dispatch_mail(email, "password", "Quota/get", &json!({})).await;

    assert!(result["list"].is_array(), "Quota/get list missing");
    let entry = &result["list"][0];
    assert_eq!(entry["accountId"], email);
    assert_eq!(entry["resourceType"], "octets");
    assert_eq!(entry["scope"], "account");
    assert_eq!(entry["types"], json!(["Email"]));
    assert_eq!(entry["hardLimit"], json!(1024 * 1024 * 1024));

    wipe(&client, email).await;
}

#[tokio::test]
async fn quota_get_zero_quota_returns_null_limit() {
    let Some(client) = test_client().await else {
        return;
    };
    let email = "jmap-quota-zero@example.invalid";
    seed_quota_account(&client, email, 0).await;

    let result = dispatch_mail(email, "password", "Quota/get", &json!({})).await;

    let entry = &result["list"][0];
    assert_eq!(entry["hardLimit"], Value::Null);
    assert_eq!(entry["limit"], json!(0));

    wipe(&client, email).await;
}
