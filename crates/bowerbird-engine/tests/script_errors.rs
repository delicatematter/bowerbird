//! An Adapter's own error marks its Indexer failing; a site down does not (#922). A real
//! Adapter Indexer polled by the Engine against a stand-in site.
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]

use crate::common;

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::Router;
use axum::http::StatusCode;
use axum::routing::get;
use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{AdapterId, IndexerId};
use bowerbird_core::plugin::IndexerProtocol;
use bowerbird_core::store::Store;
use bowerbird_core::{Event, PartState, WarningKind};
use bowerbird_engine::{Engine, Feed, Plugins};
use bowerbird_http::HttpClient;
use bowerbird_indexers::script::{ScriptHost, ScriptLimits};
use bowerbird_indexers::{Adapter, Adapters, TABLES, Tracker};
use serde_json::json;
use tempfile::TempDir;
use tokio::sync::{broadcast, watch};

const MINUTE: i64 = 60;

const LATEST: &str = r#"[{"name": "Film.2024.1080p.WEB-DL-GROUP", "link": "magnet:?xt=urn:btih:1", "at": "2024-12-06T18:43:40Z"}]"#;

/// Drops the connection with no answer.
async fn gone() -> StatusCode {
    panic!("no answer")
}

async fn site() -> String {
    let app = Router::new()
        .route("/api/latest", get(|| async { LATEST }))
        .route(
            "/api/down",
            get(|| async { (StatusCode::SERVICE_UNAVAILABLE, "down for maintenance") }),
        )
        .route("/api/gone", get(gone));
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

fn adapter(feed_request: &str, parse: &str) -> Adapter {
    serde_json::from_value(json!({ "source": format!("{feed_request}\n{parse}") })).unwrap()
}

fn latest(parse: &str) -> Adapter {
    adapter(
        r#"fn feed_request(feed) { #{ url: url(feed.url, "api/latest") } }"#,
        parse,
    )
}

struct Site {
    world: common::World,
    engine: Engine,
    events: broadcast::Receiver<bowerbird_core::LoggedEvent>,
    adapters: watch::Sender<Arc<BTreeMap<AdapterId, Adapter>>>,
    _dir: TempDir,
}

impl Site {
    async fn new() -> Self {
        Self::beside(Vec::new()).await
    }

    /// The Adapter Indexer `tracker` beside `others`.
    async fn beside(others: Vec<(&str, Arc<dyn IndexerProtocol>)>) -> Self {
        let url = site().await;
        let (dir, secrets) = bowerbird_secrets::testing::secrets();
        let indexer: Tracker = serde_json::from_value(json!({
            "adapter": "tracker", "url": url, "pages_per_search": 1,
            "rate_limit": {"calls": "6000/m", "at_once": 100},
        }))
        .unwrap();
        let id = IndexerId::new("tracker");
        let config = watch::channel(Arc::new(BTreeMap::from([(id.clone(), indexer)]))).1;
        let (adapters, adapters_rx) = watch::channel(Arc::new(BTreeMap::new()));
        let mut host = ScriptHost::new(ScriptLimits::default());
        bowerbird_indexers::register_host_functions(host.engine_mut());
        let indexers = Arc::new(bowerbird_indexers::Indexers::new(
            config,
            Adapters::new(adapters_rx),
            Arc::new(host),
            HttpClient::new().unwrap(),
            secrets,
            Store::open(dir.path().join("indexers.db"), &[TABLES]).unwrap(),
            Arc::new(|| None),
        ));
        let world = common::World::new();
        let others = common::indexers(others);
        let plugins = Plugins {
            indexers: Arc::new(move || {
                let indexer = indexers.get(&id).unwrap();
                let built: Arc<dyn IndexerProtocol> =
                    Arc::new(indexers.adapter_indexer(&id, &indexer).unwrap());
                let mut all = others();
                all.insert(id.clone(), built);
                all
            }),
            profiles: common::profiles(json!({"hd": {
                "levels": [{ "resolution": "any" }],
            }})),
            ..world.plugins()
        };
        let engine = world.engine(world.settings(), plugins);
        let events = world.bus.subscribe();
        Self {
            world,
            engine,
            events,
            adapters,
            _dir: dir,
        }
    }

    /// Saves `adapter` as the Indexer's and polls its Feed.
    async fn poll(&mut self, adapter: &Adapter, now: i64) -> Feed {
        let saved = BTreeMap::from([(AdapterId::new("tracker"), adapter.clone())]);
        self.adapters.send_replace(Arc::new(saved));
        self.engine.follow(now).await;
        self.feed("tracker").await
    }

    async fn feed(&self, indexer: &str) -> Feed {
        let feeds = self.engine.feeds().await.unwrap();
        feeds
            .into_iter()
            .find(|feed| feed.indexer_id == IndexerId::new(indexer))
            .unwrap()
    }

    /// Each `indexer_failing` Warning open now, unlike [`Site::warnings`]' changes since
    /// last asked: its Indexer, reason and message.
    async fn open(&self) -> Vec<(Option<IndexerId>, Option<String>, String)> {
        let open = self.world.open_warnings(WarningKind::IndexerFailing).await;
        open.into_iter()
            .map(|open| (open.indexer_id, open.reason, open.message))
            .collect()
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

/// Each kind of Adapter error reads failing `changed`, with the error in the Feed and the
/// Warning, raised once and closed by the next good poll.
#[tokio::test]
async fn a_script_error_is_failing() {
    let cases = [
        (
            "a Rhai error",
            latest("fn parse(response) {\n    no_such_function(response)\n}"),
            "Adapter tracker: parse: line 3",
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
            adapter(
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

/// BEHAVIORS.md 7.7: a Tracker failing a second way rewords its open Warning under the same
/// id, with its lead said once (#1785).
#[tokio::test]
async fn an_open_failing_warning_follows_the_latest_failure() {
    let mut site = Site::new().await;
    let asks = |what: &str| {
        latest(&format!(
            "fn parse(response) {{ throw challenge(\"{what}\"); }}"
        ))
    };
    let start = common::now();
    let mut said = Vec::new();
    for (minutes, what) in [(0, "a browser check"), (15, "a CAPTCHA"), (30, "a CAPTCHA")] {
        site.poll(&asks(what), start + minutes * MINUTE).await;
        let open = site.world.open_warnings(WarningKind::IndexerFailing).await;
        let [open] = open.as_slice() else {
            panic!("{what}: {open:?}")
        };
        assert_eq!(open.reason.as_deref(), Some("signed out"), "{what}");
        said.push((open.id.clone(), open.message.clone()));
    }
    let message = |what| format!("tracker: signed out: the site asks for {what}");
    let id = said[0].0.clone();
    assert_eq!(
        said,
        [
            (id.clone(), message("a browser check")),
            (id.clone(), message("a CAPTCHA")),
            (id, message("a CAPTCHA")),
        ]
    );
    let mut raised = 0;
    while let Ok(logged) = site.events.try_recv() {
        if let Event::WarningRaised { warning } = logged.event
            && warning.kind == WarningKind::IndexerFailing
        {
            raised += 1;
        }
    }
    assert_eq!(raised, 2, "raised, then reworded once");
}

/// A site that answers 503 or does not answer at all is down, not failing.
#[tokio::test]
async fn a_site_down_is_not_failing() {
    let cases = [
        (
            r#"fn feed_request(feed) { #{ url: url(feed.url, "api/down") } }"#,
            "HTTP 503",
        ),
        (
            r#"fn feed_request(feed) { #{ url: url(feed.url, "api/gone") } }"#,
            "",
        ),
    ];
    for (feed_request, said) in cases {
        let mut site = Site::new().await;
        let feed = site.poll(&adapter(feed_request, READ), common::now()).await;
        assert_eq!(feed.failing, None, "{feed_request}");
        let error = feed.error.unwrap_or_default();
        assert!(!error.is_empty() && error.contains(said), "{error}");
        assert_eq!(site.warnings(), (vec![], 0), "{feed_request}");
    }
}

/// BEHAVIORS.md 7.4: an Indexer whose Adapter no longer reads its site is shown failing with its
/// cause, and the other Indexers keep reading their Feeds and taking Releases (#1003).
#[tokio::test]
async fn a_failing_indexer_leaves_the_others_working() {
    let other = FakeFeed::new(true);
    let mut site = Site::beside(vec![("fake", other.clone())]).await;
    let broken = latest(
        r#"fn parse(response) { #{ listings: [#{ name: "A.2024.1080p", link: "magnet:?xt=urn:btih:1", published_at: "2024-12-06T18:43:40Z", seeder: 5 }] } }"#,
    );
    let start = common::now();
    site.poll(&broken, start).await;
    site.world
        .matched_film("Quillon", 2019, "hd", PartState::Missing, None)
        .await;
    let wanted = "Quillon.2019.1080p.WEB-DL-GROUP";
    other.publish([common::release_from("fake", wanted)]);

    let failing = site.poll(&broken, start + 15 * MINUTE).await;
    let cause = "unknown field `seeder`";
    assert!(
        failing.failing.unwrap_or_default().contains(cause),
        "the Feed names the cause"
    );
    let open = site.open().await;
    assert_eq!(open.len(), 1, "{open:?}");
    let (indexer, reason, message) = &open[0];
    assert_eq!(indexer.as_ref(), Some(&IndexerId::new("tracker")));
    assert_eq!(reason.as_deref(), Some("site changed"));
    assert!(message.contains(cause), "{message}");
    let working = site.feed("fake").await;
    assert_eq!(
        (
            working.seen,
            working.matched,
            working.failing,
            working.error
        ),
        (1, 1, None, None)
    );
    site.engine.tick().await.unwrap();
    let added: Vec<String> = (site.world.client.added().into_iter())
        .map(|release| release.name)
        .collect();
    assert_eq!(added, [wanted]);

    let fixed = site.poll(&latest(READ), start + 30 * MINUTE).await;
    assert_eq!((fixed.failing, fixed.error), (None, None));
    assert_eq!(site.open().await, []);
}
