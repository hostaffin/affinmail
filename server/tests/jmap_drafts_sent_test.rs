// Integration test: the real Drafts → resume → send → Sent path over IMAP/SMTP.
//
// Needs a live Dovecot (:993) + Postfix (:587) with a throwaway mailbox. Point
// MAIL_IMAP_TEST_EMAIL / MAIL_IMAP_TEST_PASSWORD at that mailbox; without them
// the test skips so the suite still passes on machines without local mail.
//
// It exercises the same code the webmail drives: jmap::dispatch_mail, which
// talks to Dovecot/Postfix through mail_imap. It creates a draft, finds it in
// Drafts, re-reads it (resume), submits it, then asserts it is gone from Drafts
// and present in Sent. Everything it creates is deleted at the end.

use affinmail_server::jmap;
use serde_json::json;

fn creds() -> Option<(String, String)> {
    let email = std::env::var("MAIL_IMAP_TEST_EMAIL").ok()?;
    let password = std::env::var("MAIL_IMAP_TEST_PASSWORD").ok()?;
    if email.trim().is_empty() || password.is_empty() {
        return None;
    }
    Some((email, password))
}

async fn query_ids(email: &str, password: &str, folder: &str) -> Vec<String> {
    let res = jmap::dispatch_mail(
        email,
        password,
        "Email/query",
        &json!({ "filter": { "inMailbox": folder }, "limit": 500 }),
    )
    .await;
    res["ids"]
        .as_array()
        .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
        .unwrap_or_default()
}

async fn subject_of(email: &str, password: &str, id: &str) -> String {
    let res = jmap::dispatch_mail(email, password, "Email/get", &json!({ "ids": [id] })).await;
    res["list"][0]["subject"].as_str().unwrap_or("").to_string()
}

#[tokio::test]
async fn draft_create_resume_send_lands_in_sent() {
    let Some((email, password)) = creds() else {
        return;
    };

    // Mailbox/get must expose the role folders (creating them if missing).
    let boxes = jmap::dispatch_mail(&email, &password, "Mailbox/get", &json!({})).await;
    let roles: Vec<String> = boxes["list"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|m| m["role"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    assert!(roles.contains(&"drafts".to_string()), "Drafts role missing");
    assert!(roles.contains(&"sent".to_string()), "Sent role missing");

    let subject = format!("M1 draft test {}", uuid::Uuid::new_v4());

    // 1. Create a draft in Drafts.
    let created = jmap::dispatch_mail(
        &email,
        &password,
        "Email/set",
        &json!({ "create": { "d1": {
            "mailboxIds": { "Drafts": true },
            "keywords": { "$draft": true },
            "from": [{ "email": email }],
            "to": [{ "email": email }],
            "cc": [{ "email": email }],
            "subject": subject,
            "bodyValues": { "text": { "value": "hello body" } },
            "textBody": [{ "partId": "text", "type": "text/plain" }]
        } } }),
    )
    .await;
    let draft_id = created["created"]["d1"]["id"]
        .as_str()
        .expect("draft create should return an id")
        .to_string();

    // 2. It appears in Drafts.
    assert!(
        query_ids(&email, &password, "Drafts").await.contains(&draft_id),
        "draft should be listed in Drafts"
    );

    // 3. Resume: the stored message round-trips subject/body/recipients.
    let full = jmap::dispatch_mail(
        &email,
        &password,
        "Email/get",
        &json!({ "ids": [draft_id.clone()] }),
    )
    .await;
    assert_eq!(full["list"][0]["subject"], json!(subject));
    assert_eq!(full["list"][0]["to"][0]["email"], json!(email));
    assert_eq!(full["list"][0]["cc"][0]["email"], json!(email));

    // 4. Send it, naming the real Sent mailbox via onSuccessUpdateEmail.
    let submitted = jmap::dispatch_mail(
        &email,
        &password,
        "EmailSubmission/set",
        &json!({
            "create": { "s1": {
                "emailId": draft_id,
                "identityId": "1",
                "envelope": {
                    "mailFrom": { "email": email },
                    "rcptTo": [{ "email": email }]
                }
            } },
            "onSuccessUpdateEmail": { "#s1": {
                "mailboxIds/Sent": true,
                "mailboxIds/Drafts": null,
                "keywords/$draft": null
            } }
        }),
    )
    .await;
    assert!(
        submitted["created"].as_object().map(|m| m.contains_key("s1")).unwrap_or(false),
        "submission failed: {}",
        submitted["notCreated"]
    );

    // 5. Gone from Drafts.
    assert!(
        !query_ids(&email, &password, "Drafts").await.contains(&draft_id),
        "draft should be removed after sending"
    );

    // 6. Present in Sent (match by the unique subject).
    let mut found_in_sent = false;
    for id in query_ids(&email, &password, "Sent").await {
        if subject_of(&email, &password, &id).await == subject {
            found_in_sent = true;
        }
    }
    assert!(found_in_sent, "sent copy missing from Sent");

    // Cleanup: delete the Sent copy (and any INBOX copy of the self-send).
    for folder in ["Sent", "INBOX"] {
        let mut ids_to_drop = vec![];
        for id in query_ids(&email, &password, folder).await {
            if subject_of(&email, &password, &id).await == subject {
                ids_to_drop.push(id);
            }
        }
        if !ids_to_drop.is_empty() {
            let _ = jmap::dispatch_mail(
                &email,
                &password,
                "Email/set",
                &json!({ "destroy": ids_to_drop }),
            )
            .await;
        }
    }
}
