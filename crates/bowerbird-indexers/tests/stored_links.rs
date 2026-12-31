//! A site's links hold keys under names no list foresees. Against a site of our own: a key
//! in a query parameter the Adapter's `plain_params` lacks drops its Listing, so no Release
//! or answer carries it; the Indexer's own key in a path segment stands as its marker, and
//! the link is still fetched after a restart.
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::extract::{Path, RawQuery, State};
use axum::http::StatusCode;
use axum::routing::get;
use bowerbird_core::id::{AdapterId, IndexerId, UserId};
use bowerbird_core::plugin::{DropReason, FetchedLink, IndexerProtocol};
use bowerbird_core::store::Store;
use bowerbird_core::{CallContext, Caller, ErrorKind, EventBus, Registry};
use bowerbird_http::HttpClient;
use bowerbird_indexers::script::{ScriptHost, ScriptLimits};
use bowerbird_indexers::{Adapter, Adapters, Indexers, TABLES, Tracker};
use bowerbird_secrets::{Plaintext, SecretName};
use serde_json::{Value, json};
use tokio::sync::watch;

/// The Indexer's own key, which the site puts in a path segment.
const KEY: &str = "made-up-path-key-0001";
/// A key the site puts under a name the Adapter does not list.
const TOKEN: &str = "made-up-token-feedface";

const SCRIPT: &str = r#"
variables: [{name: api_key, label: API Key, secret: true}]
plain_params: [id]
search: [film]
source: |
  fn feed_request(feed) { #{ url: url(feed.url, "list") } }
  fn search_request(query) { #{ url: url(query.url, "list") } }
  fn parse(response) {
      let base = response.url.split("list")[0];
      #{ listings: response.json().map(|row| #{
          name: row.name, link: base + row.link,
          info_url: if row.info != () { base + row.info },
          published_at: "2024-12-06T18:43:40Z" }) }
  }
"#;

type Fetched = Arc<Mutex<Vec<String>>>;

async fn list() -> axum::Json<Value> {
    axum::Json(json!([
        {"name": "Film.2024.1080p.WEB-DL-A", "link": format!("dl/{KEY}/a.torrent?id=1"),
         "info": "details?id=1"},
        {"name": "Film.2024.1080p.WEB-DL-B", "link": format!("dl/{KEY}/b.torrent?id=2&zq_tok={TOKEN}")},
        {"name": "Film.2024.1080p.WEB-DL-C", "link": format!("dl/{KEY}/c.torrent?id=3"),
         "info": format!("details?id=3&zq_tok={TOKEN}")},
        {"name": "Film.2024.1080p.WEB-DL-D", "link": format!("dl/{KEY}/d.torrent?id=4")},
    ]))
}

async fn download(
    State(fetched): State<Fetched>,
    Path((key, file)): Path<(String, String)>,
    RawQuery(query): RawQuery,
) -> (StatusCode, &'static str) {
    fetched
        .lock()
        .unwrap()
        .push(format!("{file}?{}", query.unwrap_or_default()));
    if key == KEY {
        (StatusCode::OK, "d8:announce0:e")
    } else {
        (StatusCode::FORBIDDEN, "")
    }
}

#[tokio::test]
async fn a_key_under_an_unlisted_name_is_never_stored_and_a_path_key_is_marked() {
    let fetched = Fetched::default();
    let app = Router::new()
        .route("/list", get(list))
        .route("/dl/{key}/{file}", get(download))
        .with_state(Arc::clone(&fetched));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await });

    let (dir, secrets) = bowerbird_secrets::testing::secrets();
    let name = SecretName::try_new("key").unwrap();
    secrets
        .set(name, Plaintext::new(KEY.to_owned()))
        .await
        .unwrap();
    let indexer: Tracker = serde_json::from_value(json!({
        "adapter": "site", "url": url, "api_key": "key",
        "pages_per_search": 1,
        "rate_limit": {"calls": "6000/m", "at_once": 100},
    }))
    .unwrap();
    let adapter: Adapter = serde_saphyr::from_str(SCRIPT).unwrap();
    let config = watch::channel(Arc::new(BTreeMap::from([(
        IndexerId::new("site"),
        indexer,
    )])))
    .1;
    let adapters = Adapters::new(
        watch::channel(Arc::new(BTreeMap::from([(
            AdapterId::new("site"),
            adapter,
        )])))
        .1,
    );
    let mut host = ScriptHost::new(ScriptLimits::default());
    bowerbird_indexers::register_host_functions(host.engine_mut());
    let host = Arc::new(host);
    let http = HttpClient::new().unwrap();
    let start = || {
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
    let id = IndexerId::new("site");
    let indexers = start();
    let built = indexers
        .adapter_indexer(&id, &indexers.get(&id).unwrap())
        .unwrap();

    let page = built.feed_page(None).await.unwrap();
    let names: Vec<&str> = page.releases.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(
        names,
        ["Film.2024.1080p.WEB-DL-A", "Film.2024.1080p.WEB-DL-D"]
    );
    assert_eq!(
        page.dropped,
        BTreeMap::from([(DropReason::BadLink, 1), (DropReason::BadInfoUrl, 1)])
    );
    let a = &page.releases[0];
    assert_eq!(
        a.link.as_str(),
        format!("{url}dl/⟦access:api_key⟧/a.torrent?id=1")
    );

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
    let call = async |name: &str, input: Value| {
        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        registry.call(context, name, input).await
    };
    let query = json!({"kind": "film", "name": "Film", "year": 2024, "ids": {}});
    let tested = call(
        "indexer_test",
        json!({"indexer_id": "site", "query": query}),
    )
    .await
    .unwrap()
    .to_string();
    assert!(tested.contains(r#""bad_link":1"#), "{tested}");

    // A Kind the header's `search` lacks is refused, not answered as a site with nothing.
    let held = async || {
        call("indexer_response", json!({"indexer_id": "site"}))
            .await
            .unwrap()
    };
    let before = held().await;
    let show = json!({"kind": "show", "name": "Film", "year": null, "ids": {}});
    let refused = call("indexer_test", json!({"indexer_id": "site", "query": show})).await;
    assert_eq!(refused.unwrap_err().kind, ErrorKind::InvalidInput);
    assert_eq!(held().await, before, "nothing was sent");

    // An unsaved Tracker: once its Adapter names the site's own key, the answer from before
    // hides it too.
    let unnamed: Adapter = serde_saphyr::from_str(SCRIPT).unwrap();
    let mut named = unnamed.clone();
    named.link_access = vec!["zq_tok".to_owned()];
    for (adapter, answers, shown) in [(unnamed, 1, true), (named, 2, false)] {
        let input = json!({
            "indexer_id": "fresh", "feed": true, "adapter": adapter,
            "tracker": {"adapter": "fresh", "url": url, "api_key": "tracker.fresh.api_key"},
            "secrets": {"tracker.fresh.api_key": KEY},
        });
        let tested = call("indexer_test", input).await.unwrap();
        assert!(tested.get("errors").is_none(), "{tested}");
        let held = call("indexer_response", json!({"indexer_id": "fresh"})).await;
        let held = held.unwrap();
        assert_eq!(
            held["responses"].as_array().unwrap().len(),
            answers,
            "{held}"
        );
        assert_eq!(held.to_string().contains(TOKEN), shown, "{held}");
    }

    // After a restart the Indexer's own key fills the path again.
    let restarted = start();
    let built = restarted
        .adapter_indexer(&id, &restarted.get(&id).unwrap())
        .unwrap();
    let file = built.fetch_link(a).await.unwrap();
    assert!(matches!(file, FetchedLink::Torrent(_)));
    assert_eq!(fetched.lock().unwrap().clone(), ["a.torrent?id=1"]);

    let stored = serde_json::to_string(&page.releases).unwrap();
    for (place, text) in [("the releases", &stored), ("indexer_test", &tested)] {
        for secret in [KEY, TOKEN] {
            assert!(!text.contains(secret), "{secret} in {place}: {text}");
        }
    }
}
