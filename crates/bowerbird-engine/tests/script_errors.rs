//! A script's own error marks its Indexer failing; a site down does not (#922). A real
//! script Indexer polled by the Engine against a stand-in site.
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]

mod common;

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::Router;
use axum::http::StatusCode;
use axum::routing::get;
use bowerbird_core::id::{IndexerId, IndexerScriptId};
use bowerbird_core::plugin::IndexerProtocol;
use bowerbird_core::{Event, WarningKind};
use bowerbird_engine::{Engine, Feed, Plugins};
use bowerbird_http::HttpClient;
use bowerbird_indexers::{Indexer, IndexerScript, IndexerScripts, TABLES};
use bowerbird_script::{ScriptHost, ScriptLimits};
use bowerbird_store::Store;
use serde_json::json;
use tempfile::TempDir;
use tokio::sync::{broadcast, watch};

const MINUTE: i64 = 60;

const LATEST: &str = r#"[{"name": "Film.2024.1080p.WEB-DL-GROUP", "link": "magnet:?xt=urn:btih:1", "at": "2024-12-06T18:43:40Z"}]"#;

async fn site() -> String {
    let app = Router::new()
        .route("/api/latest", get(|| async { LATEST }))
        .route(
            "/api/down",
            get(|| async { (StatusCode::SERVICE_UNAVAILABLE, "down for maintenance") }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await });
    url
}

const READ: &str = r#"
fn parse(response) {
    #{ listings: json(response).map(|row| #{
        name: row.name, link: row.link, published_at: row.at }) }
}
"#;

fn script(feed_request: &str, parse: &str) -> IndexerScript {
    serde_json::from_value(json!({ "source": format!("{feed_request}\n{parse}") })).unwrap()
}

fn latest(parse: &str) -> IndexerScript {
    script(
        r#"fn feed_request(feed) { #{ url: url(feed.url, "api/latest") } }"#,
        parse,
    )
}

struct Site {
    _world: common::World,
    engine: Engine,
    events: broadcast::Receiver<bowerbird_core::LoggedEvent>,
    scripts: watch::Sender<Arc<BTreeMap<IndexerScriptId, IndexerScript>>>,
    _dir: TempDir,
}

impl Site {
    async fn new() -> Self {
        let url = site().await;
        let (dir, secrets) = bowerbird_secrets::testing::secrets();
        let indexer: Indexer = serde_json::from_value(json!({
            "script": "tracker", "url": url, "max_pages": 1,
            "rate_limit": {"per_minute": 6000, "burst": 100},
        }))
        .unwrap();
        let id = IndexerId::new("tracker");
        let config = watch::channel(Arc::new(BTreeMap::from([(id.clone(), indexer)]))).1;
        let (scripts, scripts_rx) = watch::channel(Arc::new(BTreeMap::new()));
        let mut host = ScriptHost::new(ScriptLimits::default());
        bowerbird_indexers::register_host_functions(host.engine_mut());
        let indexers = Arc::new(bowerbird_indexers::Indexers::new(
            config,
            IndexerScripts::new(scripts_rx),
            Arc::new(host),
            HttpClient::new().unwrap(),
            secrets,
            Store::open(dir.path().join("indexers.db"), &[TABLES]).unwrap(),
        ));
        let world = common::World::new();
        let plugins = Plugins {
            indexers: Arc::new(move || {
                let indexer = indexers.get(&id).unwrap();
                let built: Arc<dyn IndexerProtocol> =
                    Arc::new(indexers.script_indexer(&id, &indexer).unwrap());
                BTreeMap::from([(id.clone(), built)])
            }),
            ..world.plugins()
        };
        let engine = world.engine(world.settings(), plugins);
        let events = world.bus.subscribe();
        Self {
            _world: world,
            engine,
            events,
            scripts,
            _dir: dir,
        }
    }

    /// Saves `script` as the Indexer's and polls its Feed.
    async fn poll(&mut self, script: &IndexerScript, now: i64) -> Feed {
        let saved = BTreeMap::from([(IndexerScriptId::new("tracker"), script.clone())]);
        self.scripts.send_replace(Arc::new(saved));
        self.engine.follow(now).await;
        self.engine.feeds().await.unwrap().remove(0)
    }

    /// The `indexer_failing` Warnings raised and closed since last asked.
    fn warnings(&mut self) -> (Vec<String>, usize) {
        let (mut raised, mut closed) = (Vec::new(), 0);
        while let Ok(logged) = self.events.try_recv() {
            match logged.event {
                Event::WarningRaised { warning } if warning.kind == WarningKind::IndexerFailing => {
                    assert_eq!(
                        warning.reason.as_deref(),
                        Some("site changed"),
                        "{warning:?}"
                    );
                    raised.push(warning.message);
                }
                Event::WarningClosed { warning } if warning.kind == WarningKind::IndexerFailing => {
                    closed += 1;
                }
                _ => {}
            }
        }
        (raised, closed)
    }
}

/// Each kind of script error reads failing `changed`, with the error in the Feed and the
/// Warning, raised once and closed by the next good poll.
#[tokio::test]
async fn a_script_error_is_failing() {
    let cases = [
        (
            "a Rhai error",
            latest("fn parse(response) {\n    no_such_function(response)\n}"),
            "script tracker: parse: line 3",
        ),
        (
            "the operation limit",
            latest("fn parse(response) {\n    loop { }\n}"),
            "Too many operations",
        ),
        (
            "a page serde refuses",
            latest(
                r#"fn parse(response) { #{ listings: [#{ name: "A.2024.1080p", link: "magnet:?xt=urn:btih:1", published_at: "2024-12-06T18:43:40Z", seeder: 5 }] } }"#,
            ),
            "unknown field `seeder`",
        ),
        (
            "a host outside its hosts",
            script(
                r#"fn feed_request(feed) { #{ url: "http://elsewhere.example/api" } }"#,
                READ,
            ),
            "elsewhere.example, which is not one of its hosts",
        ),
        (
            "a page not newest first",
            latest(
                r#"fn parse(response) { #{ listings: [
                    #{ name: "Older.2024.1080p", link: "magnet:?xt=urn:btih:1", published_at: "2024-12-06T18:43:40Z" },
                    #{ name: "Newer.2024.1080p", link: "magnet:?xt=urn:btih:2", published_at: "2024-12-06T18:43:41Z" },
                ] } }"#,
            ),
            "Feed not newest first",
        ),
    ];
    for (what, broken, said) in cases {
        let mut site = Site::new().await;
        let start = common::now();
        let feed = site.poll(&broken, start).await;
        let failing = feed.failing.unwrap_or_default();
        assert!(failing.contains(said), "{what}: {failing}");
        assert_eq!(feed.error.as_deref(), Some(failing.as_str()), "{what}");
        let (raised, closed) = site.warnings();
        assert_eq!(raised.len(), 1, "{what}: {raised:?}");
        assert!(raised[0].contains(said), "{what}: {raised:?}");
        assert_eq!(closed, 0, "{what}");

        site.poll(&broken, start + 15 * MINUTE).await;
        assert_eq!(site.warnings(), (vec![], 0), "{what}: raised once");

        let feed = site.poll(&latest(READ), start + 30 * MINUTE).await;
        assert_eq!((feed.failing, feed.error), (None, None), "{what}");
        assert_eq!(feed.seen, 1, "{what}");
        assert_eq!(site.warnings(), (vec![], 1), "{what}: closed");
    }
}

/// A site that answers 503 or does not answer at all is down, not failing.
#[tokio::test]
async fn a_site_down_is_not_failing() {
    let cases = [
        (
            r#"fn feed_request(feed) { #{ url: url(feed.url, "api/down") } }"#,
            "HTTP 503",
        ),
        // The Indexer's host, on a port nothing listens on.
        (
            r#"fn feed_request(feed) { #{ url: "http://127.0.0.1:1/" } }"#,
            "",
        ),
    ];
    for (feed_request, said) in cases {
        let mut site = Site::new().await;
        let feed = site.poll(&script(feed_request, READ), common::now()).await;
        assert_eq!(feed.failing, None, "{feed_request}");
        let error = feed.error.unwrap_or_default();
        assert!(!error.is_empty() && error.contains(said), "{error}");
        assert_eq!(site.warnings(), (vec![], 0), "{feed_request}");
    }
}
