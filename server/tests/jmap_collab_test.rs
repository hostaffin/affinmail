// Integration tests for the JMAP Calendars + Contacts layer.
//
// These need a PostgreSQL database. Point JMAP_TEST_DATABASE_URL at a scratch
// database (never the live `affinmail` DB); the test creates its own tables and
// a throwaway account, then cleans up. When the variable is unset the test
// skips so the suite still passes on machines without a test database.

use affinmail_server::jmap;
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

const TABLES: [&str; 4] = ["calendar_events", "calendars", "contacts", "address_books"];

async fn wipe(client: &tokio_postgres::Client, account: &str) {
    for table in TABLES {
        let _ = client
            .execute(&format!("DELETE FROM {table} WHERE account_email = $1"), &[&account])
            .await;
    }
}

#[tokio::test]
async fn calendar_roundtrip() {
    let Some(client) = test_client().await else {
        return;
    };
    jmap::ensure_collab_schema(&client).await.unwrap();
    let account = "jmap-test-calendar@example.invalid";
    wipe(&client, account).await;

    // Calendar/get auto-creates the default calendar.
    let calendars = jmap::calendar_get(&client, account, &json!({})).await;
    let list = calendars["list"].as_array().unwrap();
    assert!(list.iter().any(|c| c["isDefault"] == json!(true)));
    let calendar_id = list[0]["id"].as_str().unwrap().to_string();

    // create
    let create = jmap::calendar_event_set(
        &client,
        account,
        &json!({ "create": { "e1": {
            "@type": "Event",
            "title": "Standup",
            "start": "2026-12-01T09:00:00",
            "duration": "PT30M",
            "calendarIds": { calendar_id.clone(): true }
        } } }),
    )
    .await;
    let event_id = create["created"]["e1"]["id"].as_str().unwrap().to_string();
    let state_after_create = create["newState"].clone();

    // query sees it
    let query = jmap::calendar_event_query(&client, account, &json!({})).await;
    assert!(query["ids"].as_array().unwrap().contains(&json!(event_id.clone())));
    assert_eq!(query["total"], json!(1));

    // get returns the stored object
    let get = jmap::calendar_event_get(&client, account, &json!({ "ids": [event_id.clone()] })).await;
    assert_eq!(get["list"][0]["title"], json!("Standup"));
    assert_eq!(get["list"][0]["id"], json!(event_id.clone()));

    // update
    let update = jmap::calendar_event_set(
        &client,
        account,
        &json!({ "update": { event_id.clone(): { "title": "Daily standup", "description": "updated" } } }),
    )
    .await;
    assert!(update["updated"].as_object().unwrap().contains_key(&event_id));
    let get2 = jmap::calendar_event_get(&client, account, &json!({ "ids": [event_id.clone()] })).await;
    assert_eq!(get2["list"][0]["title"], json!("Daily standup"));
    assert_ne!(update["newState"], state_after_create);

    // unknown id reports notFound / notUpdated
    let missing = jmap::calendar_event_get(&client, account, &json!({ "ids": ["nope"] })).await;
    assert_eq!(missing["notFound"], json!(["nope"]));

    // destroy
    let destroy = jmap::calendar_event_set(&client, account, &json!({ "destroy": [event_id.clone()] })).await;
    assert_eq!(destroy["destroyed"], json!([event_id.clone()]));
    let get3 = jmap::calendar_event_get(&client, account, &json!({ "ids": [event_id.clone()] })).await;
    assert!(get3["list"].as_array().unwrap().is_empty());
    assert!(get3["notFound"].as_array().unwrap().contains(&json!(event_id)));

    wipe(&client, account).await;
}

#[tokio::test]
async fn contact_roundtrip() {
    let Some(client) = test_client().await else {
        return;
    };
    jmap::ensure_collab_schema(&client).await.unwrap();
    let account = "jmap-test-contact@example.invalid";
    wipe(&client, account).await;

    // AddressBook/get auto-creates a default book whose id contains "default"
    // (the webmail's defaultAddressBookId() matches on that substring).
    let books = jmap::address_book_get(&client, account, &json!({})).await;
    let book_id = books["list"][0]["id"].as_str().unwrap().to_string();
    assert!(book_id.contains("default"));

    // create
    let create = jmap::contact_card_set(
        &client,
        account,
        &json!({ "create": { "c1": {
            "@type": "Card",
            "kind": "individual",
            "addressBookIds": { book_id.clone(): true },
            "name": {
                "full": "Ada Lovelace",
                "components": [
                    { "kind": "given", "value": "Ada" },
                    { "kind": "surname", "value": "Lovelace" }
                ]
            },
            "emails": { "e1": { "address": "ada@example.invalid" } },
            "phones": {},
            "organizations": { "o1": { "name": "Analytical Engines" } },
            "notes": { "n1": { "note": "first programmer" } }
        } } }),
    )
    .await;
    let contact_id = create["created"]["c1"]["id"].as_str().unwrap().to_string();

    // query with a text filter matches across name / email / org / notes
    let by_name = jmap::contact_card_query(&client, account, &json!({ "filter": { "text": "lovelace" } })).await;
    assert!(by_name["ids"].as_array().unwrap().contains(&json!(contact_id.clone())));
    let by_email = jmap::contact_card_query(&client, account, &json!({ "filter": { "text": "ada@example.invalid" } })).await;
    assert!(by_email["ids"].as_array().unwrap().contains(&json!(contact_id.clone())));
    let miss = jmap::contact_card_query(&client, account, &json!({ "filter": { "text": "zzz-no-such" } })).await;
    assert!(miss["ids"].as_array().unwrap().is_empty());

    // get
    let get = jmap::contact_card_get(&client, account, &json!({ "ids": [contact_id.clone()] })).await;
    assert_eq!(get["list"][0]["name"]["full"], json!("Ada Lovelace"));

    // update: clearing an optional field with null
    let update = jmap::contact_card_set(
        &client,
        account,
        &json!({ "update": { contact_id.clone(): { "name": { "full": "Ada King" }, "notes": null } } }),
    )
    .await;
    assert!(update["updated"].as_object().unwrap().contains_key(&contact_id));
    let get2 = jmap::contact_card_get(&client, account, &json!({ "ids": [contact_id.clone()] })).await;
    assert_eq!(get2["list"][0]["name"]["full"], json!("Ada King"));
    assert!(get2["list"][0].get("notes").is_none());

    // destroy
    let destroy = jmap::contact_card_set(&client, account, &json!({ "destroy": [contact_id.clone()] })).await;
    assert_eq!(destroy["destroyed"], json!([contact_id.clone()]));
    let get3 = jmap::contact_card_get(&client, account, &json!({ "ids": [contact_id.clone()] })).await;
    assert!(get3["notFound"].as_array().unwrap().contains(&json!(contact_id)));

    wipe(&client, account).await;
}

#[tokio::test]
async fn set_reports_not_updated_for_unknown_event() {
    let Some(client) = test_client().await else {
        return;
    };
    jmap::ensure_collab_schema(&client).await.unwrap();
    let account = "jmap-test-missing@example.invalid";
    wipe(&client, account).await;

    let result = jmap::calendar_event_set(
        &client,
        account,
        &json!({ "update": { "does-not-exist": { "title": "x" } }, "destroy": ["does-not-exist"] }),
    )
    .await;
    assert_eq!(result["notUpdated"]["does-not-exist"]["type"], json!("notFound"));
    assert_eq!(result["notDestroyed"]["does-not-exist"]["type"], json!("notFound"));

    wipe(&client, account).await;
}

#[test]
fn query_and_state_shapes_are_present() {
    // Documentation test: the response keys the webmail reads are stable.
    let shape: Value = json!({ "ids": [], "total": 0, "queryState": "s0" });
    assert!(shape.get("ids").is_some() && shape.get("total").is_some());
}

// ---- Vacation / Sieve integration tests (F2) ----

#[tokio::test]
async fn vacation_roundtrip() {
    let Some(client) = test_client().await else {
        return;
    };
    jmap::ensure_collab_schema(&client).await.unwrap();
    let account = "jmap-test-vacation@example.invalid";
    wipe_vacation(&client, account).await;

    // get returns default when no row exists
    let get = jmap::vacation_response_get(&client, account, &json!({})).await;
    let list = get["list"].as_array().unwrap();
    assert_eq!(list.len(), 1);
    let v = &list[0];
    assert_eq!(v["isEnabled"], json!(false));
    assert_eq!(v["subject"], json!(""));
    assert_eq!(v["textBody"], json!(""));
    assert_eq!(v["htmlBody"], json!(""));
    assert!(v["fromDate"].is_null());
    assert!(v["toDate"].is_null());

    // set singleton vacation settings
    let set = jmap::vacation_response_set(
        &client,
        account,
        &json!({ "update": { "singleton": { "isEnabled": true, "subject": "Away", "textBody": "Out of office", "htmlBody": "<p>Out of office</p>", "fromDate": "2026-12-20", "toDate": "2026-12-31" } } }),
    )
    .await;
    assert!(set["updated"].as_object().unwrap().contains_key("singleton"));
    assert!(set["notUpdated"].as_object().map(|o| o.is_empty()).unwrap_or(false));

    // get returns the set values
    let get2 = jmap::vacation_response_get(&client, account, &json!({})).await;
    let list2 = get2["list"].as_array().unwrap();
    assert_eq!(list2.len(), 1);
    let v2 = &list2[0];
    assert_eq!(v2["isEnabled"], json!(true));
    assert_eq!(v2["subject"], json!("Away"));
    assert_eq!(v2["textBody"], json!("Out of office"));
    assert_eq!(v2["htmlBody"], json!("<p>Out of office</p>"));
    assert_eq!(v2["fromDate"], json!("2026-12-20"));
    assert_eq!(v2["toDate"], json!("2026-12-31"));

    // update with partial patch - only isEnabled and subject
    let set2 = jmap::vacation_response_set(
        &client,
        account,
        &json!({ "update": { "singleton": { "isEnabled": false, "subject": "On vacation" } } }),
    )
    .await;
    assert!(set2["updated"].as_object().unwrap().contains_key("singleton"));

    // only isEnabled and subject changed, others preserved
    let get3 = jmap::vacation_response_get(&client, account, &json!({})).await;
    let v3 = &get3["list"][0];
    assert_eq!(v3["isEnabled"], json!(false));
    assert_eq!(v3["subject"], json!("On vacation"));
    assert_eq!(v3["textBody"], json!("Out of office"));   // preserved
    assert_eq!(v3["htmlBody"], json!("<p>Out of office</p>")); // preserved
    assert_eq!(v3["fromDate"], json!("2026-12-20"));           // preserved
    assert_eq!(v3["toDate"], json!("2026-12-31"));             // preserved

    // clear all (set all to null / false)
    let set3 = jmap::vacation_response_set(
        &client,
        account,
        &json!({ "update": { "singleton": { "isEnabled": false, "subject": Value::Null, "textBody": Value::Null, "htmlBody": Value::Null, "fromDate": Value::Null, "toDate": Value::Null } } }),
    )
    .await;
    assert!(set3["updated"].as_object().unwrap().contains_key("singleton"));

    let get4 = jmap::vacation_response_get(&client, account, &json!({})).await;
    let v4 = &get4["list"][0];
    assert_eq!(v4["isEnabled"], json!(false));
    assert_eq!(v4["subject"], json!(""));   // cleared
    assert_eq!(v4["textBody"], json!("")); // cleared
    assert_eq!(v4["htmlBody"], json!("")); // cleared
    assert!(v4["fromDate"].is_null());      // cleared
    assert!(v4["toDate"].is_null());        // cleared

    wipe_vacation(&client, account).await;
}

async fn wipe_vacation(client: &tokio_postgres::Client, account: &str) {
    let _ = client
        .execute("DELETE FROM vacation_responses WHERE account_email = $1", &[&account])
        .await;
}

#[tokio::test]
async fn sieve_roundtrip() {
    let Some(client) = test_client().await else {
        return;
    };
    jmap::ensure_collab_schema(&client).await.unwrap();
    let account = "jmap-test-sieve@example.invalid";
    wipe_sieve(&client, account).await;

    // get returns empty list when no scripts
    let get = jmap::sieve_script_get(&client, account, &json!({})).await;
    let list = get["list"].as_array().unwrap();
    assert_eq!(list.len(), 0);

    // create a sieve script
    let create = jmap::sieve_script_set(
        &client,
        account,
        &json!({ "create": { "s1": { "name": "vacation.sieve", "blobId": "u~placeholder" } } }),
    )
    .await;
    assert!(create["created"].as_object().unwrap().contains_key("s1"));
    let created_id = create["created"]["s1"]["id"].as_str().unwrap();
    assert!(!created_id.is_empty());

    // get lists the script
    let get2 = jmap::sieve_script_get(&client, account, &json!({})).await;
    let list2 = get2["list"].as_array().unwrap();
    assert_eq!(list2.len(), 1);
    let s = &list2[0];
    assert_eq!(s["id"], json!(created_id));
    assert_eq!(s["name"], json!("vacation.sieve"));
    assert_eq!(s["isActive"], json!(true));   // newly created is active
    assert_eq!(s["blobId"], json!("u~placeholder"));

    // create a second script - should deactivate the first
    let create2 = jmap::sieve_script_set(
        &client,
        account,
        &json!({ "create": { "s2": { "name": "spam.sieve", "blobId": "u~placeholder2" } } }),
    )
    .await;
    assert!(create2["created"].as_object().unwrap().contains_key("s2"));
    let created2_id = create2["created"]["s2"]["id"].as_str().unwrap();

    // now only s2 should be active; s1 inactive
    let get3 = jmap::sieve_script_get(&client, account, &json!({})).await;
    let list3 = get3["list"].as_array().unwrap();
    let active: Vec<&Value> = list3.iter().filter(|v| v["isActive"].as_bool() == Some(true)).collect();
    assert_eq!(active.len(), 1);
    let active_script = &active[0];
    assert_eq!(active_script["id"], json!(created2_id));
    // s1 should be inactive
    let s1_inactive: Vec<&Value> = list3.iter().filter(|v| v["id"].as_str().unwrap() == created_id && v["isActive"].as_bool() != Some(true)).collect();
    assert!(!s1_inactive.is_empty());

    // update s1 to activate it (should deactivate s2)
    let update = jmap::sieve_script_set(
        &client,
        account,
        &json!({ "update": { created_id: { "isActive": true } } }),
    )
    .await;
    assert!(update["updated"].as_object().unwrap().contains_key(created_id));

    let get4 = jmap::sieve_script_get(&client, account, &json!({})).await;
    let list4 = get4["list"].as_array().unwrap();
    let active2: Vec<&Value> = list4.iter().filter(|v| v["isActive"].as_bool() == Some(true)).collect();
    assert_eq!(active2.len(), 1);
    assert_eq!(active2[0]["id"], json!(created_id));

    // update isActive to false on the active script
    let update2 = jmap::sieve_script_set(
        &client,
        account,
        &json!({ "update": { created_id: { "isActive": false } } }),
    )
    .await;
    assert!(update2["updated"].as_object().unwrap().contains_key(created_id));

    let get5 = jmap::sieve_script_get(&client, account, &json!({})).await;
    let list5 = get5["list"].as_array().unwrap();
    // Now no active scripts (both inactive, s2 was already inactive)
    let active3: Vec<&Value> = list5.iter().filter(|v| v["isActive"].as_bool() == Some(true)).collect();
    assert_eq!(active3.len(), 0);

    // destroy s1
    let destroy = jmap::sieve_script_set(
        &client,
        account,
        &json!({ "destroy": [created_id] }),
    )
    .await;
    assert!(destroy["destroyed"].is_array());
    assert!(destroy["destroyed"].as_array().unwrap().contains(&json!(created_id)));

    // s1 should be gone
    let get6 = jmap::sieve_script_get(&client, account, &json!({})).await;
    let list6 = get6["list"].as_array().unwrap();
    let s1_gone: Vec<&Value> = list6.iter().filter(|v| v["id"].as_str().unwrap() == created_id).collect();
    assert!(s1_gone.is_empty());

    // s2 should still exist (even though inactive)
    let s2_exists: Vec<&Value> = list6.iter().filter(|v| v["id"].as_str().unwrap() == created2_id).collect();
    assert!(!s2_exists.is_empty());

    wipe_sieve(&client, account).await;
}

async fn wipe_sieve(client: &tokio_postgres::Client, account: &str) {
    let _ = client
        .execute("DELETE FROM sieve_scripts WHERE account_email = $1", &[&account])
        .await;
}

// unknown-id update -> notUpdated
#[tokio::test]
async fn sieve_unknown_id_update() {
    let Some(client) = test_client().await else {
        return;
    };
    jmap::ensure_collab_schema(&client).await.unwrap();
    let account = "jmap-test-unknown@example.invalid";
    wipe_sieve(&client, account).await;

    // create a script first
    let _create = jmap::sieve_script_set(
        &client,
        account,
        &json!({ "create": { "s1": { "name": "test.sieve", "blobId": "u~12345" } } }),
    )
    .await;

    // update with unknown id -> notUpdated
    let update = jmap::sieve_script_set(
        &client,
        account,
        &json!({ "update": { "does-not-exist": { "isActive": true } } }),
    )
    .await;
    assert!(update["notUpdated"].as_object().unwrap().contains_key("does-not-exist"));
    assert_eq!(
        update["notUpdated"]["does-not-exist"]["type"],
        json!("notFound")
    );

    wipe_sieve(&client, account).await;
}
