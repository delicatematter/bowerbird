//! The path from issue #37: adding a Want sends `want_added` to a webhook sink and shows
//! it in `event_list`; an inbound Webhook added after startup can add the Want.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::Bytes;
use axum::http::HeaderMap;
use axum::routing::post;
use bowerbird_core::id::{WebhookId, WebhookSinkId};
use bowerbird_core::{CallContext, Caller, EventBus, Registry};
use bowerbird_events::{Events, Webhook, WebhookSink, signature};
use bowerbird_http::{HttpClient, HttpSettings};
use bowerbird_store::{Store, StoreSettings};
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
    let secret_file = dir.path().join("secret");
    std::fs::write(&secret_file, SECRET).unwrap();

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
        "test": { "url": format!("{receiver_url}/hook"), "secret": { "file": secret_file } }
    }))
    .unwrap();
    let (_sinks, sinks) = watch::channel(Arc::new(sinks));
    // Starts empty: the Webhook arrives as an apply would bring it, after the router is built.
    let (webhooks, webhooks_receiver) = watch::channel(Arc::new(BTreeMap::new()));
    let store = Store::new(
        StoreSettings {
            path: dir.path().join("bowerbird.db"),
        },
        &[bowerbird_events::MIGRATIONS],
    );
    let bus = EventBus::default();
    let http = HttpClient::new(&HttpSettings {
        per_host_interval_ms: 0,
        ..HttpSettings::default()
    })
    .unwrap();
    let mut registry = Registry::default();
    let profiles = bowerbird_rules::fake::want_add_profiles();
    let backups = bowerbird_store::Backups::new(
        &bowerbird_store::BackupSettings::default(),
        store.clone(),
        bus.clone(),
        dir.path().join("config"),
    );
    bowerbird_store::register(
        &mut registry,
        &store,
        &bus,
        &profiles,
        &backups,
        bowerbird_store::WantView {
            shadow: true,
            ..Default::default()
        },
        &bowerbird_store::WantSettings::default().default_profile,
    )
    .unwrap();
    bowerbird_events::register(&mut registry, &store).unwrap();
    let registry = Arc::new(registry);
    let (_jellyfin, jellyfin) = watch::channel(Arc::new(BTreeMap::new()));
    let events = Events::new(webhooks_receiver, sinks, jellyfin, store, bus, http);
    events.start_sinks().await.unwrap();
    let webhooks_url = listen(events.router(Arc::clone(&registry))).await.unwrap();
    let webhook: Webhook = serde_json::from_value(json!({
        "operation": "want_add",
        "secret": { "file": secret_file },
        "arguments": { "profile_id": "1080p" }
    }))
    .unwrap();
    webhooks.send_replace(Arc::new(BTreeMap::from([(WebhookId::new("add"), webhook)])));

    // In through the inbound Webhook; the body's fields merge with its fixed arguments.
    let client = bowerbird_http::client_builder().unwrap().build().unwrap();
    let wrong = client
        .post(format!(
            "{webhooks_url}{}/add",
            bowerbird_events::WEBHOOKS_PATH
        ))
        .bearer_auth("wrong")
        .json(&json!({"kind": "film", "name": "Dune"}))
        .send()
        .await
        .unwrap();
    assert_eq!(wrong.status(), 401, "a wrong secret is refused");
    let added: Value = client
        .post(format!(
            "{webhooks_url}{}/add",
            bowerbird_events::WEBHOOKS_PATH
        ))
        .bearer_auth(SECRET)
        .json(&json!({"kind": "film", "name": "Dune"}))
        .send()
        .await
        .unwrap()
        .json()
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

    let context = CallContext {
        caller: Caller::Local,
    };
    let listed = registry
        .call(context, "event_list", json!({}))
        .await
        .unwrap();
    assert_eq!(listed["items"][0], delivered, "the log holds what was sent");
}
