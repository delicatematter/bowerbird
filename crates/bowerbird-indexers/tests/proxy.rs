//! A Tracker's `site.proxy` (#1763): every call made for it goes through the proxy, and a proxy
//! that is down or refuses reads as the site not answering. The Tracker's host is
//! `tracker.invalid`, which no resolver knows: only the stand-in proxy reaches the site.
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]
#![allow(clippy::disallowed_methods, reason = "the test reads its fixtures")]

mod common;

use std::sync::{Arc, Mutex};

use axum::Router;
use axum::http::{Method, StatusCode, Uri};
use axum::response::{AppendHeaders, IntoResponse};
use bowerbird_core::id::IndexerId;
use bowerbird_core::plugin::{FetchedLink, IndexerProtocol, SearchQuery};
use bowerbird_core::{ErrorKind, OperationError};
use bowerbird_http::testing::StandInProxy;
use bowerbird_indexers::Indexers;
use serde_json::{Value, json};

const TORRENT: &[u8] = b"d4:infod4:name1:aee";

fn body(case: &str) -> String {
    let path = format!(
        "{}/adapters/tracker_three/fixtures/{case}.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let fixture: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    fixture["response"]["body"].as_str().unwrap().to_owned()
}

/// An Tracker Three that signs in, lists the recorded Feed for any list page, and serves a torrent
/// file. What it was asked comes back.
async fn site() -> (std::net::SocketAddr, Arc<Mutex<Vec<String>>>) {
    let asked: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = Arc::clone(&asked);
    let app = Router::new().fallback(move |method: Method, uri: Uri| async move {
        let download = uri
            .query()
            .is_some_and(|query| query.contains("action=download"));
        let step = if download { "download" } else { uri.path() };
        seen.lock().unwrap().push(format!("{method} {step}"));
        match (method, step) {
            (Method::POST, "/login.php") => {
                let cookies = [
                    ("location", "index.php"),
                    ("set-cookie", "PHPSESSID=made-up-session; path=/"),
                    ("set-cookie", "pass=made-up-pass-0123456789; path=/"),
                ];
                (StatusCode::FOUND, AppendHeaders(cookies)).into_response()
            }
            (Method::GET, "/index.php") => body("login-signed-in").into_response(),
            (Method::GET, "download") => TORRENT.into_response(),
            (Method::GET, "/torrents.php") => {
                let link = "<a href=\"torrents.php?action=download&id=1&key=made-up-key\"></a>";
                format!("{}{link}", body("feed")).into_response()
            }
            _ => StatusCode::NOT_FOUND.into_response(),
        }
    });
    let url = common::serve(app).await;
    let address = url.trim_start_matches("http://").trim_end_matches('/');
    (address.parse().unwrap(), asked)
}

fn indexers(trackers: &[(&str, Value)]) -> (Indexers, tempfile::TempDir) {
    let (dir, _) = bowerbird_secrets::testing::secrets_with(&[
        ("username", common::USERNAME),
        ("password", common::PASSWORD),
    ]);
    let trackers: Vec<(IndexerId, Value)> = (trackers.iter())
        .map(|(id, fields)| (IndexerId::new(*id), fields.clone()))
        .collect();
    let (indexers, _) = common::open_trackers("tracker_three", &trackers, dir.path());
    (indexers, dir)
}

fn built(indexers: &Indexers, id: &str) -> Arc<dyn IndexerProtocol> {
    let id = IndexerId::new(id);
    Arc::new(
        indexers
            .adapter_indexer(&id, &indexers.get(&id).unwrap())
            .unwrap(),
    )
}

fn film() -> SearchQuery {
    serde_json::from_value(json!({"kind": "film", "name": "A Made Up Film", "ids": {}})).unwrap()
}

#[tokio::test]
async fn a_tracker_with_a_proxy_signs_in_polls_searches_and_fetches_through_it() {
    let (address, asked) = site().await;
    let proxy = StandInProxy::start(Some(address)).await.unwrap();
    let direct = format!("http://{address}/");
    let (indexers, _dir) = indexers(&[
        (
            "proxied",
            json!({"url": "http://tracker.invalid/", "proxy": proxy.url}),
        ),
        ("direct", json!({"url": direct})),
    ]);
    let id = IndexerId::new("proxied");
    let adapter = indexers.adapter_indexer(&id, &indexers.get(&id).unwrap());
    let adapter = adapter.unwrap();
    let page = adapter.feed_page(None).await.unwrap();
    assert_eq!(page.releases.len(), 25, "the recorded Feed");
    let found = adapter.search_releases(&film(), false).await.unwrap();
    let release = found.releases.first().unwrap();
    let fetched = adapter.fetch_link(release).await.unwrap();
    assert!(matches!(fetched, FetchedLink::Torrent(file) if file.0 == TORRENT));
    let steps = [
        "POST /login.php",
        "GET /index.php",
        "GET /torrents.php",
        "GET /torrents.php",
        "GET download",
    ];
    assert_eq!(*asked.lock().unwrap(), steps);
    let through = proxy.asked();
    assert!(!through.is_empty());
    let hosts = through
        .iter()
        .all(|line| line.contains("http://tracker.invalid/"));
    assert!(hosts, "{through:?}");

    let page = built(&indexers, "direct").feed_page(None).await.unwrap();
    assert_eq!(page.releases.len(), 25);
    assert_eq!(
        asked.lock().unwrap().len(),
        steps.len() + 3,
        "signed in and polled"
    );
    assert_eq!(
        proxy.asked(),
        through,
        "the Tracker with no proxy went direct"
    );
}

/// One more search than the day's sign-ins, each failing on the proxy: none counted, none
/// held, and the site never reached.
async fn through_a_proxy_that_fails(proxy: &str, hint: &str) {
    let (indexers, _dir) = indexers(&[(
        "alpha",
        json!({"url": "https://tracker.invalid/", "proxy": proxy}),
    )]);
    let id = IndexerId::new("alpha");
    let adapter = indexers.adapter_indexer(&id, &indexers.get(&id).unwrap());
    let adapter = adapter.unwrap();
    let address = proxy.trim_start_matches("http://");
    for _ in 0..=bowerbird_indexers::SIGN_INS_PER_DAY {
        let error: OperationError = adapter.search_releases(&film(), false).await.unwrap_err();
        assert_eq!(error.kind, ErrorKind::Unavailable, "{error:?}");
        assert_eq!(error.indexer_failing, None, "{error:?}");
        let named = format!("tracker.invalid through proxy {address}: ");
        assert!(error.message.starts_with(&named), "{error:?}");
        let said = error.hint.unwrap_or_default();
        assert!(said.contains(hint) && said.contains(address), "{said}");
    }
}

#[tokio::test]
async fn a_proxy_that_is_down_reads_as_not_answering_and_costs_no_sign_in() {
    let address = bowerbird_http::testing::REFUSING;
    let down = format!("http://{address}");
    through_a_proxy_that_fails(&down, "nothing listens").await;
}

#[tokio::test]
async fn a_proxy_that_refuses_the_host_reads_as_not_answering_and_costs_no_sign_in() {
    let refusing = StandInProxy::start(None).await.unwrap();
    through_a_proxy_that_fails(&refusing.url, "would not reach").await;
    let asked = refusing.asked();
    assert_eq!(
        asked.len(),
        bowerbird_indexers::SIGN_INS_PER_DAY as usize + 1
    );
    assert!(
        asked
            .iter()
            .all(|line| line == "CONNECT tracker.invalid:443")
    );
}

/// A proxy that stays down is tried once per Feed poll's worth: four sign-ins an hour, then
/// none until the first is an hour old. Each reads as the site not answering.
#[tokio::test]
async fn a_proxy_that_refuses_is_tried_four_times_an_hour() {
    let refusing = StandInProxy::start(None).await.unwrap();
    let (indexers, _dir) = indexers(&[(
        "alpha",
        json!({"url": "https://tracker.invalid/", "proxy": refusing.url}),
    )]);
    let id = IndexerId::new("alpha");
    let adapter = indexers.adapter_indexer(&id, &indexers.get(&id).unwrap());
    let adapter = adapter.unwrap();
    let cap = bowerbird_indexers::UNANSWERED_SIGN_INS_PER_HOUR;
    for call in 0..cap + 2 {
        let error = adapter.search_releases(&film(), false).await.unwrap_err();
        assert!(error.unanswered(), "{error:?}");
        assert_eq!(error.indexer_failing, None, "{error:?}");
        let capped = error
            .message
            .contains("sign-ins unanswered within the hour");
        assert_eq!(capped, call >= cap, "{error:?}");
    }
    assert_eq!(refusing.asked().len(), cap);
}
