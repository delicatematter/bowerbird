//! Fixtures kept with an Adapter, through the operations: no key and no cookie in them.
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]

mod common;

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::Router;
use axum::extract::Query;
use axum::routing::get;
use bowerbird_core::id::{AdapterId, IndexerId, UserId};
use bowerbird_core::store::Store;
use bowerbird_core::{CallContext, Caller, EventBus, OperationError, Registry};
use bowerbird_http::HttpClient;
use bowerbird_indexers::script::{ScriptHost, ScriptLimits};
use bowerbird_indexers::{Adapter, Adapters, Indexers, TABLES, Tracker, built_in};
use bowerbird_secrets::{Plaintext, SecretName};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::sync::watch;

/// Not key-shaped, so only marking keeps it out of a fixture.
const KEY: &str = "made-up+key/=";

/// A made-up key of `length` characters, built here so no key is ever in the tree.
fn made_up(length: usize) -> String {
    "f3a9".chars().cycle().take(length).collect()
}

/// A site that echoes its key in the body and sets a session cookie.
const KEYED: &str = r#"
access: [api_key]
plain_params: [id]
source: |
  fn feed_request(feed) { #{ url: url(feed.url, "keyed", #{ apikey: access("api_key") }) } }
  fn parse(response) {
      #{ listings: [#{ name: "Lantern.Harbor.2022.1080p.WEB-DL-GRP",
                       link: response.json().link, published_at: "2024-12-06T18:43:40Z" }] }
  }
"#;

async fn keyed(
    Query(query): Query<BTreeMap<String, String>>,
) -> ([(&'static str, String); 1], String) {
    assert_eq!(
        query.get("apikey").map(String::as_str),
        Some(KEY),
        "the key was sent"
    );
    let encoded: String = url::form_urlencoded::byte_serialize(KEY.as_bytes()).collect();
    let body = json!({ "you": KEY, "link": format!("http://127.0.0.1/dl/1?passkey={encoded}") });
    (
        [("set-cookie", format!("sid={}; Path=/", made_up(32)))],
        body.to_string(),
    )
}

/// Tracker `keyed` on the added Adapter `keyed`, and the added `my-tracker_three`, a copy of
/// built-in `tracker_three`.
struct Run {
    registry: Registry,
    _dir: TempDir,
}

impl Run {
    async fn new() -> Self {
        let url = common::serve(Router::new().route("/keyed", get(keyed))).await;
        let (dir, secrets) = bowerbird_secrets::testing::secrets();
        let name = SecretName::try_new("key").unwrap();
        secrets
            .set(name, Plaintext::new(KEY.to_owned()))
            .await
            .unwrap();
        let tracker_three = built_in()[&AdapterId::new("tracker_three")].clone();
        let configured: BTreeMap<AdapterId, Adapter> = BTreeMap::from([
            (
                AdapterId::new("keyed"),
                serde_saphyr::from_str(KEYED).unwrap(),
            ),
            (AdapterId::new("my-tracker_three"), tracker_three),
        ]);
        let tracker: Tracker = serde_json::from_value(json!({
            "adapter": "keyed",
            "site": {"url": url, "access": {"api_key": "key"}},
            "rate_limit": {"calls": "6000/m", "burst": 100},
        }))
        .unwrap();
        let trackers = BTreeMap::from([(IndexerId::new("keyed"), tracker)]);
        let mut host = ScriptHost::new(ScriptLimits::default());
        bowerbird_indexers::register_host_functions(host.engine_mut());
        let indexers = Indexers::new(
            watch::channel(Arc::new(trackers)).1,
            Adapters::new(watch::channel(Arc::new(configured)).1),
            Arc::new(host),
            HttpClient::new().unwrap(),
            secrets,
            Store::open(
                dir.path().join("bowerbird.db"),
                &[TABLES, bowerbird_auth::TABLES],
            )
            .unwrap(),
            Arc::new(|| None),
        );
        let mut registry = Registry::default();
        bowerbird_indexers::register(&mut registry, &Arc::new(indexers), &EventBus::default(), 10)
            .unwrap();
        Self {
            registry,
            _dir: dir,
        }
    }

    async fn call(&self, name: &str, input: Value) -> Result<Value, OperationError> {
        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        self.registry.call(context, name, input).await
    }

    async fn fixtures(&self, adapter: &str) -> Vec<Value> {
        let listed = self
            .call("adapter_fixture_list", json!({ "adapter": adapter }))
            .await
            .unwrap();
        listed["fixtures"].as_array().unwrap().clone()
    }
}

/// A Feed page by hand, its body holding `body`.
fn by_hand(body: &str) -> Value {
    json!({ "response": { "function": "feed_request", "response": {
        "status": 200, "url": "https://site.example/browse?id=1", "headers": {},
        "body": body, "state": null,
    }}})
}

#[tokio::test]
async fn a_kept_answer_with_a_key_shaped_run_is_refused_and_never_shows_it() {
    let run = Run::new().await;
    let key = made_up(32);
    let body = format!("<a href=\"/rss?feed=all\">RSS</a>\n  <input value=\"{key}\">");
    let refused = run
        .call(
            "adapter_fixture_keep",
            json!({ "adapter": "keyed", "name": "feed", "from": by_hand(&body) }),
        )
        .await
        .unwrap_err();
    let said = serde_json::to_string(&refused).unwrap();
    assert!(!said.contains(&key), "the value is never shown: {said}");
    assert!(
        refused
            .message
            .contains("response.body line 2, column 17, 32 long"),
        "says where and how long: {said}"
    );
    assert!(run.fixtures("keyed").await.is_empty(), "nothing kept");

    // Under a parameter the Adapter's `plain_params` names, the same run is an id.
    let named = format!("<a href=\"/details?id={key}\">a Release</a>");
    let kept = run
        .call(
            "adapter_fixture_keep",
            json!({ "adapter": "keyed", "name": "feed", "from": by_hand(&named) }),
        )
        .await
        .unwrap();
    assert_eq!(kept["response"]["body"], named, "kept as given");
}

#[tokio::test]
async fn a_recent_answer_kept_as_a_fixture_reads_back_with_markers_and_no_cookie() {
    let run = Run::new().await;
    let page = run
        .call(
            "indexer_test",
            json!({ "indexer_id": "keyed", "feed": true }),
        )
        .await
        .unwrap();
    assert_eq!(page["releases"].as_array().unwrap().len(), 1, "{page}");
    let kept = run
        .call(
            "adapter_fixture_keep",
            json!({
                "adapter": "keyed", "name": "feed", "expect": {"at_least": 1},
                "from": {"recent": {"indexer_id": "keyed", "index": 0}},
            }),
        )
        .await
        .unwrap();
    assert_eq!(kept["name"], "feed", "{kept}");
    assert_eq!(kept["change"], "kept", "{kept}");
    let again = run
        .call(
            "adapter_fixture_keep",
            json!({
                "adapter": "keyed", "name": "feed", "expect": {"at_least": 1},
                "from": {"recent": {"indexer_id": "keyed", "index": 0}},
            }),
        )
        .await
        .unwrap();
    assert_eq!(
        again["change"],
        Value::Null,
        "the same again changes nothing: {again}"
    );
    assert_eq!(again["kept_at"], kept["kept_at"], "{again}");

    let fixtures = run.fixtures("keyed").await;
    assert_eq!(fixtures.len(), 1, "{fixtures:?}");
    let fixture = &fixtures[0];
    assert_eq!(fixture["function"], "feed_request", "{fixture}");
    assert_eq!(fixture["expect"], json!({"at_least": 1}), "{fixture}");
    assert!(fixture["kept_at"].is_string(), "{fixture}");
    let response = fixture["response"].to_string();
    assert!(!response.contains("made-up"), "no key value: {response}");
    assert!(
        fixture["response"]["body"]
            .as_str()
            .unwrap()
            .contains("⟦access:api_key⟧"),
        "the key as its marker: {response}"
    );
    assert!(
        fixture["response"]["url"]
            .as_str()
            .unwrap()
            .contains("apikey=⟦access:api_key"),
        "{response}"
    );
    assert_eq!(
        fixture["response"]["headers"]["set-cookie"], "<set-cookie>",
        "no cookie: {response}"
    );

    // A cookie written back by hand is refused.
    let mut cookie = fixture["response"].clone();
    cookie["headers"]["set-cookie"] = json!("sid=a; Path=/");
    let refused = run
        .call(
            "adapter_fixture_keep",
            json!({ "adapter": "keyed", "name": "cookie", "from": {"response": {
                "function": "feed_request", "response": cookie,
            }}}),
        )
        .await
        .unwrap_err();
    assert!(refused.message.contains("set-cookie"), "{refused:?}");
    assert!(!refused.message.contains("sid=a"), "{refused:?}");

    // So is one under a header named as a capture names it.
    let mut cookie = fixture["response"].clone();
    cookie["headers"] = json!({"Set-Cookie": "sid=a; Path=/"});
    let refused = run
        .call(
            "adapter_fixture_keep",
            json!({ "adapter": "keyed", "name": "cookie", "from": {"response": {
                "function": "feed_request", "response": cookie,
            }}}),
        )
        .await
        .unwrap_err();
    assert!(refused.message.contains("set-cookie"), "{refused:?}");
}

#[tokio::test]
async fn a_copy_takes_its_fixtures_from_the_built_in() {
    let run = Run::new().await;
    let built_in = run.fixtures("tracker_three").await;
    let wrong = (built_in.iter())
        .find(|fixture| fixture["name"] == "login-wrong-password")
        .unwrap();
    assert!(built_in.len() > 5, "tracker_three's own: {}", built_in.len());
    for name in ["login-wrong-password", "search-show"] {
        run.call(
            "adapter_fixture_keep",
            json!({
                "adapter": "my-tracker_three", "name": name,
                "from": {"fixture": {"adapter": "tracker_three", "name": name}},
            }),
        )
        .await
        .unwrap();
    }
    let copied = run.fixtures("my-tracker_three").await;
    let names: Vec<&str> = (copied.iter())
        .map(|fixture| fixture["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["login-wrong-password", "search-show"], "by name");
    assert_eq!(
        copied[0]["response"], wrong["response"],
        "the same response"
    );
    assert_eq!(
        copied[0]["expect"],
        json!({"failure": "signed_out"}),
        "its expectation comes with it"
    );
    assert_eq!(
        copied[1]["expect"],
        json!({"at_least": 11}),
        "{}",
        copied[1]
    );
    let none = run
        .call(
            "adapter_fixture_keep",
            json!({
                "adapter": "my-tracker_three", "name": "x",
                "from": {"fixture": {"adapter": "tracker_three", "name": "no-such"}},
            }),
        )
        .await
        .unwrap_err();
    assert!(none.message.contains("no fixture no-such"), "{none:?}");
}

#[tokio::test]
async fn a_built_in_fixture_cannot_be_removed() {
    let run = Run::new().await;
    let refused = run
        .call(
            "adapter_fixture_remove",
            json!({ "adapter": "tracker_three", "name": "feed" }),
        )
        .await
        .unwrap_err();
    assert!(refused.message.contains("read only"), "{refused:?}");
    let kept = run
        .call(
            "adapter_fixture_keep",
            json!({ "adapter": "tracker_three", "name": "mine", "from": by_hand("[]") }),
        )
        .await
        .unwrap_err();
    assert!(kept.message.contains("read only"), "{kept:?}");
    let names: Vec<Value> = (run.fixtures("tracker_three").await.iter())
        .map(|fixture| fixture["name"].clone())
        .collect();
    assert!(names.contains(&json!("feed")), "{names:?}");

    // An added Adapter's fixture goes.
    run.call(
        "adapter_fixture_keep",
        json!({ "adapter": "keyed", "name": "mine", "from": by_hand("[]") }),
    )
    .await
    .unwrap();
    let removed = run
        .call(
            "adapter_fixture_remove",
            json!({ "adapter": "keyed", "name": "mine" }),
        )
        .await
        .unwrap();
    assert_eq!(removed, json!({"removed": "mine"}), "{removed}");
    assert!(run.fixtures("keyed").await.is_empty(), "gone");
}
