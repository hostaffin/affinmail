// Integration tests for F-052 auto-suspension enforcement + persistence.
//
// These need a PostgreSQL database. Point SUSPENSION_TEST_DATABASE_URL (or
// JMAP_TEST_DATABASE_URL) at a scratch database — never the live `affinmail`
// DB. The test creates its own tables + a throwaway domain, then cleans up.
// When neither variable is set the test skips, so the suite still passes on
// machines without a test database.

use affinmail_server::{auto_suspend, provision_db};
use serde_json::json;
use tokio_postgres::NoTls;

async fn test_client() -> Option<tokio_postgres::Client> {
    let url = std::env::var("SUSPENSION_TEST_DATABASE_URL")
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

async fn wipe(client: &tokio_postgres::Client, domain: &str) {
    let _ = client
        .execute(
            "DELETE FROM domain_suspensions WHERE domain_id IN (SELECT id FROM mail_domains WHERE domain = $1)",
            &[&domain],
        )
        .await;
    let _ = client
        .execute("DELETE FROM mail_domains WHERE domain = $1", &[&domain])
        .await;
}

fn hard_bounce_log(domain: &str) -> String {
    // Real Postfix shape: sender on the qmgr from=<> line, recipient on the
    // smtp delivery lines, joined by queue id. 100 delivered + 6 hard
    // bounces = 6/106 attempts = 5.7% > 5% threshold. Timestamps anchored
    // to now so the 24h window in compute_domain_stats keeps them.
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let mut log = String::new();
    for i in 0..100 {
        log.push_str(&format!(
            "{now} s postfix/qmgr[1]: {i:010X}: from=<alice@{domain}>, size=100, nrcpt=1 (queue active)\n"
        ));
        log.push_str(&format!(
            "{now} s postfix/smtp[2]: {i:010X}: to=<bob@recipient.example>, relay=mx.recipient.example[192.0.2.1]:25, delay=1, delays=0/0/1/0, dsn=2.0.0, status=sent (250 2.0.0 Ok)\n"
        ));
    }
    for i in 100..106 {
        log.push_str(&format!(
            "{now} s postfix/qmgr[1]: {i:010X}: from=<alice@{domain}>, size=100, nrcpt=1 (queue active)\n"
        ));
        log.push_str(&format!(
            "{now} s postfix/smtp[2]: {i:010X}: to=<gone@recipient.example>, relay=mx.recipient.example[192.0.2.1]:25, delay=1, delays=0/0/1/0, dsn=5.1.1, status=bounced (host mx.recipient.example said: 550 5.1.1 User unknown)\n"
        ));
    }
    log
}

#[tokio::test]
async fn evaluate_persist_hold_unsuspend_release() {
    let Some(client) = test_client().await else {
        return;
    };
    provision_db::ensure_suspension_schema(&client).await.unwrap();
    let domain = "scratch-suspend.example.invalid";
    wipe(&client, domain).await;
    client
        .execute(
            "INSERT INTO mail_domains (domain, active) VALUES ($1, TRUE)",
            &[&domain],
        )
        .await
        .unwrap();

    // 1. Evaluate: a hard-bounce trigger fires for the domain.
    let stats = auto_suspend::compute_domain_stats(
        &hard_bounce_log(domain),
        &[domain.to_string()],
        &std::collections::HashMap::new(),
    );
    let results = auto_suspend::evaluate_all_triggers(&stats);
    assert_eq!(results.len(), 1);
    let trigger = results[0].triggers[0].kind().to_string();
    assert_eq!(trigger, "hard_bounce");

    // 2. Persist the suspension (what the evaluate endpoint does on a hit).
    assert_eq!(provision_db::is_domain_suspended(&client, domain).await.unwrap(), None);
    provision_db::apply_suspension(
        &client,
        domain,
        &trigger,
        "test auto-suspend",
        Some(chrono::Utc::now() + chrono::Duration::hours(24)),
        &json!({ "sent": 100, "hard_bounces": 6 }),
        0,
    )
    .await
    .unwrap();

    // Flag persisted on mail_domains.
    let state = provision_db::get_suspension_by_domain(&client, domain)
        .await
        .unwrap()
        .expect("suspension row");
    assert!(state.outbound_suspended);
    assert_eq!(state.suspension_count, 1);
    assert_eq!(state.suspend_trigger.as_deref(), Some("hard_bounce"));

    // 3. A send attempt is held: the gate reports the domain suspended.
    let reason = provision_db::is_domain_suspended(&client, domain)
        .await
        .unwrap()
        .expect("send must be held");
    assert!(reason.contains("test auto-suspend"));

    // History has one open row with a stats snapshot + prior count.
    let history = provision_db::list_suspension_history(&client, domain)
        .await
        .unwrap();
    assert_eq!(history.len(), 1);
    assert!(history[0]["unsuspended_at"].is_null());
    assert_eq!(history[0]["stats_snapshot"]["hard_bounces"], json!(6));
    assert_eq!(history[0]["prior_suspension_count"], json!(0));

    // 4. Unsuspend: held mail is released.
    provision_db::clear_suspension(&client, domain, "admin review action")
        .await
        .unwrap();
    assert_eq!(provision_db::is_domain_suspended(&client, domain).await.unwrap(), None);

    let history = provision_db::list_suspension_history(&client, domain)
        .await
        .unwrap();
    assert_eq!(history.len(), 1);
    assert!(!history[0]["unsuspended_at"].is_null());
    assert_eq!(history[0]["unsuspend_reason"], json!("admin review action"));

    wipe(&client, domain).await;
}

#[tokio::test]
async fn third_suspension_is_manual_review_only() {
    let Some(client) = test_client().await else {
        return;
    };
    provision_db::ensure_suspension_schema(&client).await.unwrap();
    let domain = "scratch-suspend-repeat.example.invalid";
    wipe(&client, domain).await;
    client
        .execute(
            "INSERT INTO mail_domains (domain, active) VALUES ($1, TRUE)",
            &[&domain],
        )
        .await
        .unwrap();

    // Suspension 1 and 2 allow auto-unsuspend; the 3rd is manual-review-only.
    provision_db::apply_suspension(&client, domain, "hard_bounce", "r1", None, &json!({}), 0)
        .await
        .unwrap();
    provision_db::clear_suspension(&client, domain, "unsuspend 1").await.unwrap();
    provision_db::apply_suspension(&client, domain, "hard_bounce", "r2", None, &json!({}), 1)
        .await
        .unwrap();
    provision_db::clear_suspension(&client, domain, "unsuspend 2").await.unwrap();

    let prior = provision_db::get_suspension_by_domain(&client, domain)
        .await
        .unwrap()
        .unwrap()
        .suspension_count;
    assert_eq!(prior, 2);
    assert!(auto_suspend::is_manual_review_only(prior));

    provision_db::apply_suspension(&client, domain, "hard_bounce", "r3", None, &json!({}), prior)
        .await
        .unwrap();
    let state = provision_db::get_suspension_by_domain(&client, domain)
        .await
        .unwrap()
        .unwrap();
    assert!(state.outbound_suspended);
    assert!(state.auto_unsuspend_at.is_none());
    assert_eq!(state.suspension_count, 3);

    let history = provision_db::list_suspension_history(&client, domain)
        .await
        .unwrap();
    assert_eq!(history.len(), 3);

    wipe(&client, domain).await;
}
