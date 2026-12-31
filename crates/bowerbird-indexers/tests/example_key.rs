//! The made-up `example-key` Adapter carries the API key in a header the Tracker names,
//! where no URL redaction reaches, and takes the authkey from the links in the site's answer.
//! Against a site of our own serving its fixtures with that value in, the key must reach the
//! site, the authkey must reach it only in a link fetch, and neither may appear in a log line, error, stored link or operation answer; an Event about an
//! Indexer carries the error text.
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]
#![allow(clippy::disallowed_methods, reason = "the test reads its fixtures")]

use std::collections::BTreeMap;
use std::io::Write;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::extract::RawQuery;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use bowerbird_core::id::IndexerId;
use bowerbird_core::plugin::IndexerProtocol;
use bowerbird_core::store::Store;
use bowerbird_core::{CallContext, Caller, EventBus, Registry};
use bowerbird_http::HttpClient;
use bowerbird_indexers::script::{ScriptHost, ScriptLimits};
use bowerbird_indexers::{Adapters, Indexers, TABLES, Tracker};
use bowerbird_secrets::{Plaintext, SecretName};
use serde_json::{Value, json};
use tokio::sync::watch;

const KEY: &str = "0f3a9c27b1d84e6f5a2c9e0b7d1f4a83";
/// Another than the variable's `example`.
const HEADER: &str = "x-made-up-key";
const AUTHKEY: &str = "authkey-test-value-6c1e";

fn fixture_body(case: &str) -> String {
    let path = format!(
        "{}/adapters/example-key/fixtures/{case}.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let fixture: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    fixture["response"]["body"].as_str().unwrap().to_owned()
}

#[derive(Clone, Default)]
struct Site {
    /// The key each API call carried, in the header the Tracker names.
    asked: Arc<Mutex<Vec<Option<String>>>>,
    /// Each link fetch's query.
    fetched: Arc<Mutex<Vec<String>>>,
    /// Our address, standing in for key.example in the links.
    base: Arc<Mutex<String>>,
}

/// The Feed for the right key, its links holding the account's authkey; the wrong-key answer for any other.
async fn api(State(site): State<Site>, headers: HeaderMap) -> (StatusCode, String) {
    let key = headers
        .get(HEADER)
        .map(|key| key.to_str().unwrap().to_owned());
    site.asked.lock().unwrap().push(key.clone());
    if key.as_deref() != Some(KEY) {
        return (StatusCode::UNAUTHORIZED, fixture_body("wrong-key"));
    }
    let base = site.base.lock().unwrap().clone();
    let answer = fixture_body("feed")
        .replace("⟦access:authkey⟧", AUTHKEY)
        .replace("https://key.example/", &base);
    (StatusCode::OK, answer)
}

async fn torrent(State(site): State<Site>, RawQuery(query): RawQuery) -> &'static str {
    site.fetched.lock().unwrap().push(query.unwrap_or_default());
    "d8:announce0:e"
}

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl Write for Log {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn the_api_key_reaches_the_site_and_nothing_else() {
    let log = Log::default();
    let writer = log.clone();
    tracing::subscriber::set_global_default(
        tracing_subscriber::fmt()
            .with_max_level(tracing::Level::TRACE)
            .with_writer(move || writer.clone())
            .finish(),
    )
    .unwrap();

    let site = Site::default();
    let app = Router::new()
        .route("/api", post(api))
        .route("/dl", get(torrent))
        .with_state(site.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    site.base.lock().unwrap().clone_from(&url);
    tokio::spawn(async move { axum::serve(listener, app).await });

    let (dir, secrets) = bowerbird_secrets::testing::secrets();
    for (name, value) in [("key", KEY), ("wrong", "a-key-the-site-does-not-know")] {
        let name = SecretName::try_new(name).unwrap();
        let value = Plaintext::new(value.to_owned());
        secrets.set(name, value).await.unwrap();
    }
    let mut items = BTreeMap::new();
    for (id, key) in [("ours", "key"), ("wrong", "wrong")] {
        let indexer: Tracker = serde_json::from_value(json!({
            "adapter": "example-key", "url": url, "api_key": key, "variables": {"key_header": HEADER},
            "rate_limit": {"calls": "6000/m", "at_once": 100}, "pages_per_search": 1,
        }))
        .unwrap();
        items.insert(IndexerId::new(id), indexer);
    }
    let mut host = ScriptHost::new(ScriptLimits::default());
    bowerbird_indexers::register_host_functions(host.engine_mut());
    let http = HttpClient::new().unwrap();
    let host = Arc::new(host);
    let config = watch::channel(Arc::new(items)).1;
    let adapters = Adapters::new(watch::channel(Arc::new(bowerbird_indexers::shipped().clone())).1);
    let new_indexers = || {
        Arc::new(Indexers::new(
            config.clone(),
            adapters.clone(),
            Arc::clone(&host),
            http.clone(),
            secrets.clone(),
            Store::open(dir.path().join("bowerbird.db"), &[TABLES]).unwrap(),
            Arc::new(|| None),
        ))
    };
    let indexers = new_indexers();
    let mut registry = Registry::default();
    bowerbird_indexers::register(
        &mut registry,
        &indexers,
        &EventBus::default(),
        10,
        Arc::new(|_| Box::pin(async {})),
        bowerbird_settings::config::no_source(),
    )
    .unwrap();
    let call = |name: &'static str, input: Value| {
        let registry = &registry;
        async move {
            let context = CallContext {
                caller: Caller::User(bowerbird_core::id::UserId::generate()),
            };
            match registry.call(context, name, input).await {
                Ok(answer) => answer.to_string(),
                Err(error) => serde_json::to_string(&error).unwrap(),
            }
        }
    };
    let query = json!({"kind": "show", "name": "Quiet Harbor", "season": 3, "number": 7,
                       "ids": {"tvdb_id": 900_001}});

    let mut texts = vec![
        (
            "indexer_test",
            call(
                "indexer_test",
                json!({"indexer_id": "ours", "query": query}),
            )
            .await,
        ),
        (
            "indexer_test, wrong key",
            call(
                "indexer_test",
                json!({"indexer_id": "wrong", "query": query}),
            )
            .await,
        ),
        (
            "indexer_response",
            call("indexer_response", json!({"indexer_id": "ours"})).await,
        ),
        (
            "indexer_response, wrong key",
            call("indexer_response", json!({"indexer_id": "wrong"})).await,
        ),
        ("tracker_list", call("tracker_list", json!({})).await),
    ];
    let mut releases = Vec::new();
    for id in ["ours", "wrong"] {
        let id = IndexerId::new(id);
        let built = indexers
            .adapter_indexer(&id, &indexers.get(&id).unwrap())
            .unwrap();
        let polled = match built.feed_page(None).await {
            Ok(page) => {
                releases.extend(page.releases.clone());
                serde_json::to_string(&page.releases).unwrap()
            }
            Err(error) => serde_json::to_string(&error).unwrap(),
        };
        texts.push(("a feed poll", polled));
    }

    let ours = IndexerId::new("ours");
    let release = releases.first().unwrap();
    assert!(
        release.link.as_str().contains("authkey=⟦access:authkey⟧"),
        "the stored link is marked: {}",
        release.link.as_str()
    );
    let built = indexers
        .adapter_indexer(&ours, &indexers.get(&ours).unwrap())
        .unwrap();
    built.fetch_link(release).await.unwrap();
    let fetched = site.fetched.lock().unwrap().clone();
    assert_eq!(fetched.len(), 1, "{fetched:?}");
    assert!(
        fetched[0].contains(&format!("authkey={AUTHKEY}")),
        "the link fetch carries it: {}",
        fetched[0]
    );
    // After a restart nothing is learned until the site answers again.
    let restarted = new_indexers();
    let built = restarted
        .adapter_indexer(&ours, &restarted.get(&ours).unwrap())
        .unwrap();
    let waiting = built.fetch_link(release).await.unwrap_err();
    assert_eq!(
        waiting.kind,
        bowerbird_core::ErrorKind::Unavailable,
        "{waiting:?}"
    );
    texts.push((
        "a link fetch after a restart",
        serde_json::to_string(&waiting).unwrap(),
    ));

    let asked = site.asked.lock().unwrap().clone();
    assert_eq!(asked.len(), 4, "{asked:?}");
    assert_eq!(asked[0].as_deref(), Some(KEY), "the site got the key");
    assert!(
        texts[0].1.contains("Quiet.Harbor.S01.720p.BluRay.x264-GRP"),
        "{}",
        texts[0].1
    );
    // Held as `...AABB...`; qBittorrent reports lowercase.
    assert!(
        texts[0]
            .1
            .contains(r#""info_hash":"00112233445566778899aabbccddeeff00112233""#),
        "{}",
        texts[0].1
    );
    assert!(texts[1].1.contains("forbidden"), "{}", texts[1].1);
    assert!(texts[2].1.contains("⟦access:api_key⟧"), "{}", texts[2].1);

    let log = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
    assert!(!log.is_empty(), "no log was captured");
    texts.push(("the log", log));
    let mut found = Vec::new();
    for (place, text) in &texts {
        for secret in [KEY, AUTHKEY] {
            if text.contains(secret) {
                found.push(format!("{secret} in {place}: {text}"));
            }
        }
    }
    assert!(found.is_empty(), "{}", found.join("\n"));
}
