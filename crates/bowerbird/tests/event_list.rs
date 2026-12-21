//! A reader of every Event follows `event_list` as its description says: `oldest_first`, then
//! `after` the last Event read, across a restart.
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]

use std::path::Path;
use std::sync::Arc;

use bowerbird::events::Outlets;
use bowerbird_core::id::UserId;
use bowerbird_core::store::{Store, event_log};
use bowerbird_core::{CallContext, Caller, Event, EventBus, Registry};
use bowerbird_http::HttpClient;
use serde_json::{Value, json};
use tokio::sync::watch;

fn open(path: &Path) -> (Store, Registry) {
    let store = Store::open(path.to_owned(), &[bowerbird::events::TABLES]).unwrap();
    let (_, sinks) = watch::channel(Arc::default());
    let (_, secrets) = bowerbird_secrets::testing::secrets_with(&[]);
    let outlets = Outlets::new(
        sinks,
        watch::channel(Arc::default()).1,
        store.clone(),
        EventBus::default(),
        HttpClient::new().unwrap(),
        secrets,
    );
    let mut registry = Registry::default();
    bowerbird::events::register(&mut registry, &store, &outlets).unwrap();
    (store, registry)
}

async fn log(store: &Store, by: &[&str]) {
    for by in by {
        let event = Event::OnboardingSkipped {
            by: (*by).to_owned(),
        };
        store
            .call(move |connection| event_log::append(connection, &event))
            .await
            .unwrap();
    }
}

async fn read(registry: &Registry, input: Value) -> Value {
    let context = CallContext {
        caller: Caller::User(UserId::generate()),
    };
    registry.call(context, "event_list", input).await.unwrap()
}

/// Reads pages of `limit` after `cursor` until one is empty; answers who each Event names
/// and the new cursor.
async fn follow(registry: &Registry, cursor: Option<String>, limit: u32) -> (Vec<String>, String) {
    let mut seen = Vec::new();
    let mut input = match &cursor {
        Some(id) => json!({"after": id, "limit": limit}),
        None => json!({"oldest_first": true, "limit": limit}),
    };
    let mut cursor = cursor;
    loop {
        let page = read(registry, input).await;
        let items = page["items"].as_array().unwrap();
        if items.is_empty() {
            return (seen, cursor.unwrap());
        }
        for item in items {
            seen.push(item["by"].as_str().unwrap().to_owned());
        }
        let last = items.last().unwrap()["id"].as_str().unwrap().to_owned();
        input = json!({"after": last, "limit": limit});
        cursor = Some(last);
    }
}

#[tokio::test]
async fn a_reader_sees_every_event_once_in_order_across_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("bowerbird.db");
    let (store, registry) = open(&path);
    log(&store, &["a", "b", "c"]).await;

    let (seen, cursor) = follow(&registry, None, 2).await;
    assert_eq!(seen, ["a", "b", "c"]);

    let nothing = json!({"after": cursor, "limit": 2});
    let once = read(&registry, nothing.clone()).await;
    assert_eq!(once["items"], json!([]));
    assert_eq!(once["next_offset"], Value::Null);
    assert_eq!(
        read(&registry, nothing).await,
        once,
        "nothing new, same answer"
    );

    log(&store, &["d"]).await;
    let (seen, cursor) = follow(&registry, Some(cursor), 2).await;
    assert_eq!(seen, ["d"]);

    drop(registry);
    drop(store);
    let (store, registry) = open(&path);
    log(&store, &["e", "f", "g"]).await;
    let (seen, _) = follow(&registry, Some(cursor), 2).await;
    assert_eq!(seen, ["e", "f", "g"]);
}
