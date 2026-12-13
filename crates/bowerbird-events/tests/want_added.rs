//! The path from issue #37: adding a Want sends `want_added` to a webhook sink and shows
//! it in `event_list`.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::Bytes;
use axum::http::HeaderMap;
use axum::routing::post;
use bowerbird_core::id::{UserId, WebhookSinkId};
use bowerbird_core::{CallContext, Caller, EventBus, Registry};
use bowerbird_events::{Events, WebhookSink, signature};
use bowerbird_http::HttpClient;
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::sync::{mpsc, watch};

const SECRET: &str = "s3cret";

async fn listen(router: Router) -> std::io::Result<String> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let url = format!("http://{}", listener.local_addr()?);
    tokio::spawn(async move { axum::serve(listener, router).await });
    Ok(url)
}

#[tokio::test]
async fn a_new_want_reaches_the_sink_and_the_event_list() {
    let dir = tempfile::tempdir().unwrap();
    let (_secrets_dir, secrets) = bowerbird_secrets::testing::secrets_with(&[("hook", SECRET)]);

    let (received, mut deliveries) = mpsc::unbounded_channel();
    let receiver = Router::new().route(
        "/hook",
        post(move |headers: HeaderMap, body: Bytes| {
            let received = received.clone();
            async move {
                let signature = headers[signature::HEADER].to_str().unwrap().to_owned();
                received.send((signature, body)).unwrap();
            }
        }),
    );
    let receiver_url = listen(receiver).await.unwrap();

    let sinks: BTreeMap<WebhookSinkId, WebhookSink> = serde_json::from_value(json!({
        "test": { "url": format!("{receiver_url}/hook"), "secret": "hook" }
    }))
    .unwrap();
    let (_sinks, sinks) = watch::channel(Arc::new(sinks));
    let store = bowerbird_store::testing::store(&dir);
    let bus = EventBus::default();
    let http = HttpClient::new().unwrap();
    let mut registry = Registry::default();
    let profiles = bowerbird_rules::Profiles::builtin();
    bowerbird_store::register(
        &mut registry,
        &store,
        &bus,
        &profiles,
        &tokio::sync::watch::channel(Arc::new(std::collections::BTreeMap::new())).1,
        // No Library, so nowhere to refuse.
        &(Arc::new(|_: &rusqlite::Connection, _: &bowerbird_core::Title| Ok(None))
            as bowerbird_store::want::ReadOnlyMediaPathOf),
        &(Arc::new(|_: &rusqlite::Connection, _: &bowerbird_core::id::MediaPathId| Ok(()))
            as bowerbird_store::warning::KeepReadOnly),
        &(Arc::new(Default::default) as bowerbird_store::want::IndexerPrioritiesOf),
        bowerbird_auth::NEW_WANT_PROFILES,
        &bowerbird_store::testing::no_profile_change(),
    )
    .unwrap();
    bowerbird_events::register(&mut registry, &store).unwrap();
    let registry = Arc::new(registry);
    let (_jellyfin, jellyfin) = watch::channel(Arc::new(BTreeMap::new()));
    let events = Events::new(sinks, jellyfin, store, bus, http, secrets);
    events.start_sinks().await.unwrap();
    let context = CallContext {
        caller: Caller::User(UserId::generate()),
    };
    let added = registry
        .call(
            context.clone(),
            "want_add",
            json!({"kind": "film", "name": "Dune", "profile_id": "1080p"}),
        )
        .await
        .unwrap();
    assert_eq!(added["title"]["name"], "Dune");

    let (signature, body) = tokio::time::timeout(Duration::from_secs(10), deliveries.recv())
        .await
        .expect("the sink delivers within the timeout")
        .unwrap();
    assert!(
        signature::verify(SECRET, &body, &signature),
        "signed with the sink's secret"
    );
    let delivered: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(delivered["name"], "want_added");
    assert_eq!(delivered["want"]["id"], added["id"]);

    let listed = registry
        .call(context, "event_list", json!({}))
        .await
        .unwrap();
    assert_eq!(listed["items"][0], delivered, "the log holds what was sent");
}
