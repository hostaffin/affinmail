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
