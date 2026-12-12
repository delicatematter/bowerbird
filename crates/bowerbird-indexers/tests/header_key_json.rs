//! The built-in `header-key-json` script against a small site in its shape: the requests
//! it sends, which the fixtures (`parse` only) cannot show.
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::extract::{RawQuery, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::get;
use bowerbird_core::config::ConfigKind;
use bowerbird_core::id::{IndexerId, IndexerScriptId};
use bowerbird_core::plugin::{FetchedLink, IndexerProtocol, SearchQuery};
use bowerbird_core::{ErrorKind, ExternalIds, Kind};
use bowerbird_http::{HttpClient, HttpSettings};
use bowerbird_indexers::{IndexerScript, IndexerScripts, Indexers};
use bowerbird_script::{ScriptHost, ScriptSettings};
use bowerbird_torznab::Indexer;
use serde_json::json;
use tempfile::TempDir;
use tokio::sync::watch;

const KEY: &str = "header-key-json-test-key";

/// Path, raw query and `x-api-key` of each call.
type Asked = Arc<Mutex<Vec<(String, String, Option<String>)>>>;

fn record(asked: &Asked, path: &str, query: Option<String>, headers: &HeaderMap) -> bool {
    let key = headers
        .get("x-api-key")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let keyed = key.as_deref() == Some(KEY);
    let entry = (path.to_owned(), query.unwrap_or_default(), key);
    asked.lock().unwrap().push(entry);
    keyed
}

async fn torrents(
    State(asked): State<Asked>,
    headers: HeaderMap,
    RawQuery(query): RawQuery,
) -> (StatusCode, String) {
    if !record(&asked, "torrents", query, &headers) {
        return (StatusCode::UNAUTHORIZED, r#""Unauthorized""#.to_owned());
    }
    let rows = json!([
        {"id": 2, "name": "Dune.2021.1080p.BluRay.x264-GRP", "category": 6, "size": 1_503_238_554,
         "seeders": 12, "leechers": 3, "added": "2026-12-12 14:00:00", "imdbid2": "tt1160419",
         "frileech": 0},
        {"id": 1, "name": "Severance.S02E05.1080p.WEB.h264-GRP", "category": 9, "size": "700000000",
         "seeders": "4", "leechers": "0", "added": "2026-12-12 13:00:00", "imdbid2": "",
         "frileech": "1"},
    ]);
    (StatusCode::OK, rows.to_string())
}

async fn download(State(asked): State<Asked>, headers: HeaderMap) -> (StatusCode, &'static str) {
    if record(&asked, "download", None, &headers) {
        (StatusCode::OK, "d8:announce0:e")
    } else {
        (StatusCode::UNAUTHORIZED, "")
    }
}

struct Run {
    indexers: Indexers,
    asked: Asked,
    _dir: TempDir,
}

impl Run {
    async fn new() -> Self {
        let asked = Asked::default();
        let app = Router::new()
            .route("/api/v1/torrents", get(torrents))
            .route("/api/v1/torrents/download/{id}", get(download))
            .with_state(Arc::clone(&asked));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await });

        let dir = TempDir::new().unwrap();
        std::fs::write(dir.path().join("key"), KEY).unwrap();
        std::fs::write(dir.path().join("wrong"), "not-the-key").unwrap();
        let mut indexers = BTreeMap::new();
        for (id, file) in [("tracker", "key"), ("wrong-key", "wrong")] {
            let indexer: Indexer = serde_json::from_value(json!({
                "protocol": "script", "script": "header-key-json", "url": url,
                "rate_limit": {"per_minute": 6000, "burst": 100},
                "access": {"api_key": {"file": dir.path().join(file)}},
            }))
            .unwrap();
            indexers.insert(IndexerId::new(id), indexer);
        }
        let mut host = ScriptHost::new(ScriptSettings::default());
        bowerbird_indexers::register_host_functions(host.engine_mut());
        let none: BTreeMap<IndexerScriptId, IndexerScript> = BTreeMap::new();
        let http = HttpClient::new(&HttpSettings {
            per_host_interval_ms: 0,
            ..HttpSettings::default()
        })
        .unwrap();
        let indexers = Indexers::new(
            watch::channel(Arc::new(indexers)).1,
            IndexerScripts::new(watch::channel(Arc::new(none)).1),
            Arc::new(host),
            http,
        );
        Self {
            indexers,
            asked,
            _dir: dir,
        }
    }

    fn indexer(&self, id: &str) -> Arc<dyn IndexerProtocol> {
        let id = IndexerId::new(id);
        let indexer = self.indexers.get(&id).unwrap();
        self.indexers.build_one(&id, &indexer).unwrap()
    }

    fn last(&self) -> (String, String, Option<String>) {
        self.asked.lock().unwrap().last().cloned().unwrap()
    }
}

fn dune() -> SearchQuery {
    SearchQuery {
        kind: Kind::Film,
        name: "Dune".to_owned(),
        year: Some(2021),
        ids: ExternalIds {
            tmdb_id: Some(438_631),
            imdb_id: Some("tt1160419".to_owned()),
            tvdb_id: None,
        },
        season: None,
        number: None,
        air_date: None,
        absolute: None,
    }
}

#[tokio::test]
async fn the_key_goes_in_a_header_on_every_call_and_never_into_a_link() {
    let run = Run::new().await;
    let tracker = run.indexer("tracker");

    let page = tracker.feed_page(None).await.unwrap();
    let (_, query, key) = run.last();
    assert_eq!(key.as_deref(), Some(KEY));
    assert!(query.contains("categories[]=6&"), "{query}");
    assert!(query.contains("categories[]=9&"), "both Kinds: {query}");
    assert!(query.contains("index=0&"), "{query}");
    assert!(query.contains("searchText=&"), "no words: {query}");
    let names: Vec<&str> = page.releases.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "Dune.2021.1080p.BluRay.x264-GRP",
            "Severance.S02E05.1080p.WEB.h264-GRP"
        ]
    );
    let top = &page.releases[0];
    assert_eq!(top.published_at.as_deref(), Some("2026-12-12T12:00:00Z"));
    assert_eq!(page.releases[1].bytes, Some(700_000_000), "text numbers");
    assert!(page.next.is_none(), "a short page is the last");
    assert!(!top.link.as_str().contains(KEY), "{}", top.link.as_str());

    tracker.search(&dune()).await.unwrap();
    let (_, query, _) = run.last();
    assert!(
        query.contains("searchText=tt1160419&"),
        "the id alone: {query}"
    );
    assert!(!query.contains("categories[]=9&"), "films only: {query}");

    let fetched = tracker.fetch_link(top).await.unwrap();
    assert!(matches!(fetched, FetchedLink::Torrent(_)));
    let (path, _, key) = run.last();
    assert_eq!((path.as_str(), key.as_deref()), ("download", Some(KEY)));
}

#[test]
fn the_playground_example_is_a_valid_indexer() {
    let dir = TempDir::new().unwrap();
    let key = dir.path().join("key");
    std::fs::write(&key, KEY).unwrap();
    let yaml = include_str!("../../../playground/real-tracker.yaml.example").replace(
        "~/.config/bowerbird-playground/secrets/tracker.apikey",
        key.to_str().unwrap(),
    );
    let indexer: Indexer = serde_saphyr::from_str(&yaml).unwrap();
    let errors = indexer.validate();
    assert!(errors.is_empty(), "{errors:?}");
}

#[tokio::test]
async fn a_wrong_key_is_signed_out() {
    let run = Run::new().await;
    let refused = run.indexer("wrong-key").feed_page(None).await.unwrap_err();
    assert_eq!(refused.kind, ErrorKind::Forbidden, "{refused:?}");
}
