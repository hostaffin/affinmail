// Integration tests for the scheduled-send store + dispatcher.
//
// Point SCHEDULE_TEST_DATABASE_URL (or JMAP_TEST_DATABASE_URL) at a scratch
// database/schema — never the live `affinmail` DB. The test creates the table,
// a throwaway account, and cleans up. When the variable is unset it skips.
//
// The end-to-end branch (schedule ~1 min out -> dispatcher -> Sent + recipient
// INBOX) needs the real Dovecot/Postfix stack and a mailbox with a decryptable
// vault password, so it only runs when SCHEDULE_E2E=1 is set (Lily's live
// environment); the store/dispatcher logic is covered against PG regardless.

use affinmail_server::provision_db;
use affinmail_server::schedule;
use chrono::{Duration, Utc};
use std::sync::OnceLock;
use tokio::sync::Mutex;
use tokio_postgres::NoTls;

/// dispatch_once claims every due row in the database, so tests that drive the
/// dispatcher must not run concurrently against the same scratch DB.
fn db_lock() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

async fn test_client() -> Option<tokio_postgres::Client> {
    let url = std::env::var("SCHEDULE_TEST_DATABASE_URL")
        .or_else(|_| std::env::var("JMAP_TEST_DATABASE_URL"))
        .ok()?;
    if url.trim().is_empty() {
        return None;
    }
    let (client, connection) = tokio_postgres::connect(&url, NoTls).await.ok()?;
    tokio::spawn(async move {
        let _ = connection.await;
    });
    Some(client)
}

async fn wipe(client: &tokio_postgres::Client, account: &str) {
    let _ = client
        .execute("DELETE FROM scheduled_messages WHERE account_email = $1", &[&account])
        .await;
}

async fn insert_row(
    client: &tokio_postgres::Client,
    account: &str,
    send_at: chrono::DateTime<Utc>,
    status: &str,
) -> uuid::Uuid {
    let row = client
        .query_one(
            "INSERT INTO scheduled_messages
                 (account_email, sender, to_addrs, subject, body, send_at, status)
             VALUES ($1,$2,$3,$4,$5,$6,$7)
             RETURNING id",
            &[
                &account,
                &account,
                &"peer@example.invalid".to_string(),
                &"scheduled test",
                &"body",
                &send_at,
                &status,
            ],
        )
        .await
        .unwrap();
    row.get(0)
}

async fn status_of(client: &tokio_postgres::Client, id: uuid::Uuid) -> String {
    client
        .query_one("SELECT status FROM scheduled_messages WHERE id = $1", &[&id])
        .await
        .unwrap()
        .get(0)
}

/// The dispatcher decrypts the captured schedule-time password and the
/// mail-users vault password with the process VAULT_KEY. Tests set a known key
/// when the environment does not already provide one, so crypto round-trips.
const TEST_VAULT_KEY: &str =
    "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn ensure_vault_key() {
    if provision_db::vault_key_from_env().is_none() {
        std::env::set_var("VAULT_KEY", TEST_VAULT_KEY);
    }
}

fn encrypt(password: &str) -> String {
    let key = provision_db::vault_key_from_env().expect("vault key configured");
    affinmail_server::routes::import_mail::encrypt_with_key(&key, password).unwrap()
}

fn sample_row(account: &str, password_vault: Option<String>) -> schedule::ScheduledRow {
    schedule::ScheduledRow {
        id: uuid::Uuid::new_v4().to_string(),
        account_email: account.to_string(),
        sender: account.to_string(),
        to_addrs: "peer@example.invalid".to_string(),
        cc_addrs: String::new(),
        bcc_addrs: String::new(),
        subject: "m2fu".to_string(),
        body: "body".to_string(),
        html_body: None,
        password_vault,
        send_at: Utc::now(),
        status: "pending".to_string(),
        last_error: None,
        sent_at: None,
        created_at: Utc::now(),
    }
}

#[tokio::test]
async fn store_create_update_cancel_lifecycle() {
    let Some(client) = test_client().await else {
        return;
    };
    schedule::ensure_scheduled_schema(&client).await.unwrap();
    let account = "schedule-test-owner@example.invalid";
    wipe(&client, account).await;

    // A pending row in the future.
    let id = insert_row(&client, account, Utc::now() + Duration::hours(2), "pending").await;
    assert_eq!(status_of(&client, id).await, "pending");

    // Another account cannot see it.
    let other_count: i64 = client
        .query_one(
            "SELECT count(*) FROM scheduled_messages WHERE account_email = $1 AND id = $2",
            &[&"someone-else@example.invalid", &id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(other_count, 0);

    // Update the time (content stays).
    let new_time = Utc::now() + Duration::hours(3);
    let updated = client
        .execute(
            "UPDATE scheduled_messages SET send_at = $1 WHERE id = $2 AND account_email = $3 AND status = 'pending'",
            &[&new_time, &id, &account],
        )
        .await
        .unwrap();
    assert_eq!(updated, 1);

    // Cancel.
    let cancelled = client
        .execute(
            "UPDATE scheduled_messages SET status = 'cancelled' WHERE id = $1 AND account_email = $2 AND status = 'pending'",
            &[&id, &account],
        )
        .await
        .unwrap();
    assert_eq!(cancelled, 1);
    assert_eq!(status_of(&client, id).await, "cancelled");

    // Cancelling again fails (not pending).
    let again = client
        .execute(
            "UPDATE scheduled_messages SET status = 'cancelled' WHERE id = $1 AND account_email = $2 AND status = 'pending'",
            &[&id, &account],
        )
        .await
        .unwrap();
    assert_eq!(again, 0);

    wipe(&client, account).await;
}

#[tokio::test]
async fn dispatch_only_claims_due_pending_rows() {
    let Some(client) = test_client().await else {
        return;
    };
    let _guard = db_lock().lock().await;
    schedule::ensure_scheduled_schema(&client).await.unwrap();
    let account = "schedule-test-dispatch@example.invalid";
    wipe(&client, account).await;

    // A past pending row has no vault password, so dispatch will attempt it and
    // mark it failed — proving the row was selected. A future row stays pending.
    let due = insert_row(&client, account, Utc::now() - Duration::minutes(2), "pending").await;
    let future = insert_row(&client, account, Utc::now() + Duration::hours(2), "pending").await;
    let cancelled = insert_row(&client, account, Utc::now() - Duration::minutes(2), "cancelled").await;

    let (sent, failed) = schedule::dispatch_once(&client).await.unwrap();
    let _ = sent;
    // The due row was claimed and failed (no vault password in scratch schema).
    assert!(failed >= 1);
    assert_eq!(status_of(&client, due).await, "failed");
    assert_eq!(status_of(&client, future).await, "pending");
    assert_eq!(status_of(&client, cancelled).await, "cancelled");

    // The failure carries the real reason.
    let err: Option<String> = client
        .query_one("SELECT last_error FROM scheduled_messages WHERE id = $1", &[&due])
        .await
        .unwrap()
        .get(0);
    assert!(err.is_some(), "failed row must record the real error");

    wipe(&client, account).await;
}

#[tokio::test]
async fn stale_lease_is_reclaimed() {
    let Some(client) = test_client().await else {
        return;
    };
    let _guard = db_lock().lock().await;
    schedule::ensure_scheduled_schema(&client).await.unwrap();
    let account = "schedule-test-lease@example.invalid";
    wipe(&client, account).await;

    // Due row with a fresh lease is not claimed by another dispatcher; an old
    // lease is reclaimed and the row is attempted.
    let fresh = insert_row(&client, account, Utc::now() - Duration::minutes(1), "pending").await;
    client
        .execute(
            "UPDATE scheduled_messages SET locked_at = NOW() WHERE id = $1",
            &[&fresh],
        )
        .await
        .unwrap();
    let _ = schedule::dispatch_once(&client).await.unwrap();
    assert_eq!(status_of(&client, fresh).await, "pending");

    client
        .execute(
            "UPDATE scheduled_messages SET locked_at = NOW() - interval '10 minutes' WHERE id = $1",
            &[&fresh],
        )
        .await
        .unwrap();
    let _ = schedule::dispatch_once(&client).await.unwrap();
    assert_eq!(status_of(&client, fresh).await, "failed");

    wipe(&client, account).await;
}

/// The captured schedule-time password must be used even when the mailbox has no
/// vault row at all (the live case: a throwaway mailbox with no secret_vault).
#[tokio::test]
async fn schedule_time_password_used_when_vault_absent() {
    ensure_vault_key();
    let Some(client) = test_client().await else {
        return;
    };
    let account = "m2fu-novault@example.invalid";
    let _ = client
        .execute("DELETE FROM mail_users WHERE email = $1", &[&account])
        .await;

    let row = sample_row(account, Some(encrypt("FreshPw-1")));
    let got = schedule::resolve_password(&client, &row)
        .await
        .expect("schedule-time password must resolve without a vault row");
    assert_eq!(got, "FreshPw-1");
}

/// A stale vault password must not win over the password captured at schedule
/// time, and a legacy row with no captured password still falls back to the vault.
#[tokio::test]
async fn schedule_time_password_beats_stale_vault() {
    ensure_vault_key();
    let Some(client) = test_client().await else {
        return;
    };
    let account = "m2fu-stale@example.invalid";
    let stale = encrypt("StalePw-0");
    client
        .execute(
            "INSERT INTO mail_users (email, password, secret_vault)
             VALUES ($1,$2,$3)
             ON CONFLICT (email) DO UPDATE SET password = EXCLUDED.password, secret_vault = EXCLUDED.secret_vault",
            &[&account, &"{BLF-CRYPT}placeholder", &stale],
        )
        .await
        .unwrap();

    let row = sample_row(account, Some(encrypt("FreshPw-1")));
    let got = schedule::resolve_password(&client, &row).await.unwrap();
    assert_eq!(got, "FreshPw-1", "schedule-time password must beat the stale vault");

    // Legacy row (captured before this feature): vault is the only source.
    let legacy = sample_row(account, None);
    let got = schedule::resolve_password(&client, &legacy).await.unwrap();
    assert_eq!(got, "StalePw-0");

    let _ = client
        .execute("DELETE FROM mail_users WHERE email = $1", &[&account])
        .await;
}

/// The dispatcher must get past password recovery for a captured row even when
/// the mailbox has no vault row: it is never marked failed with the old
/// "no stored vault password" reason.
#[tokio::test]
async fn dispatch_does_not_need_vault_when_password_captured() {
    ensure_vault_key();
    let Some(client) = test_client().await else {
        return;
    };
    let _guard = db_lock().lock().await;
    schedule::ensure_scheduled_schema(&client).await.unwrap();
    let account = "m2fu-dispatch@example.invalid";
    wipe(&client, account).await;
    let _ = client
        .execute("DELETE FROM mail_users WHERE email = $1", &[&account])
        .await;

    let id: uuid::Uuid = client
        .query_one(
            "INSERT INTO scheduled_messages
                 (account_email, sender, to_addrs, subject, body, password_vault, send_at)
             VALUES ($1,$1,'peer@example.invalid','m2fu','body',$2, NOW() - interval '1 second')
             RETURNING id",
            &[&account, &encrypt("FreshPw-1")],
        )
        .await
        .unwrap()
        .get(0);

    let _ = schedule::dispatch_once(&client).await.unwrap();
    let err: Option<String> = client
        .query_one("SELECT last_error FROM scheduled_messages WHERE id = $1", &[&id])
        .await
        .unwrap()
        .get(0);
    assert!(
        !err.as_deref().unwrap_or("").contains("no stored vault password"),
        "dispatcher still depended on the vault: {err:?}"
    );

    wipe(&client, account).await;
}

/// Live end-to-end: needs the mail stack and a real mailbox. Opt-in only.
/// Usage: SCHEDULE_TEST_DATABASE_URL=... SCHEDULE_E2E=1 \
///        SCHEDULE_E2E_EMAIL=alice@... SCHEDULE_E2E_PEER=bob@... cargo test ...
#[tokio::test]
async fn e2e_schedule_delivers_to_sent_and_inbox() {
    if std::env::var("SCHEDULE_E2E").ok().as_deref() != Some("1") {
        return;
    }
    let Some(client) = test_client().await else {
        return;
    };
    let _guard = db_lock().lock().await;
    schedule::ensure_scheduled_schema(&client).await.unwrap();
    let email = std::env::var("SCHEDULE_E2E_EMAIL").expect("SCHEDULE_E2E_EMAIL");
    let peer = std::env::var("SCHEDULE_E2E_PEER").expect("SCHEDULE_E2E_PEER");
    let peer_pass = std::env::var("SCHEDULE_E2E_PEER_PASS").expect("SCHEDULE_E2E_PEER_PASS");
    wipe(&client, &email).await;

    let subject = format!("scheduled e2e {}", uuid::Uuid::new_v4());
    let row = client
        .query_one(
            "INSERT INTO scheduled_messages
                 (account_email, sender, to_addrs, subject, body, send_at)
             VALUES ($1,$2,$3,$4,$5, NOW() - interval '1 second')
             RETURNING id",
            &[&email, &email, &peer, &subject, &"scheduled body"],
        )
        .await
        .unwrap();
    let id: uuid::Uuid = row.get(0);

    let (sent, failed) = schedule::dispatch_once(&client).await.unwrap();
    assert!(sent >= 1, "expected a send, got failed={failed}");
    assert_eq!(status_of(&client, id).await, "sent");

    // The message reaches the recipient's INBOX (local delivery).
    let mut found = false;
    for _ in 0..10 {
        let msgs = affinmail_server::mail_imap::list_messages(
            peer.clone(),
            peer_pass.clone(),
            "INBOX".to_string(),
            20,
            0,
        )
        .await
        .unwrap_or_default();
        if msgs.iter().any(|m| m.subject == subject) {
            found = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    }
    assert!(found, "scheduled message did not arrive in the peer INBOX");

    wipe(&client, &email).await;
}
