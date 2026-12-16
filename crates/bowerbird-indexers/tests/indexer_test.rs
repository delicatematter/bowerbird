//! `indexer_test` on recorded responses: an unsaved script runs on the host every saved
//! one runs on, under its limits, with no network.
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]
#![allow(clippy::disallowed_methods, reason = "the test reads the fixtures")]

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use bowerbird_core::id::{IndexerId, TrackerScriptId, UserId};
use bowerbird_core::{CallContext, Caller, EventBus, Registry};
use bowerbird_http::HttpClient;
use bowerbird_indexers::{IndexerScripts, Indexers, TABLES, Tracker, TrackerScript, built_in};
use bowerbird_script::{ScriptHost, ScriptLimits};
use bowerbird_store::Store;
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::sync::watch;

/// The operations over Indexer `alpha` (built-in `tracker_three`) and no saved script, and the bus
/// they publish on.
fn registry() -> (Registry, EventBus, TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let indexer: Tracker = serde_json::from_value(json!({
        "script": "tracker_three", "site": {"url": "https://tracker-three.example/"},
    }))
    .unwrap();
    let mut host = ScriptHost::new(ScriptLimits::default());
    bowerbird_indexers::register_host_functions(host.engine_mut());
    let none: BTreeMap<TrackerScriptId, TrackerScript> = BTreeMap::new();
    let indexers = Indexers::new(
        watch::channel(Arc::new(BTreeMap::from([(IndexerId::new("alpha"), indexer)]))).1,
        IndexerScripts::new(watch::channel(Arc::new(none)).1),
        Arc::new(host),
        HttpClient::new().unwrap(),
        bowerbird_secrets::testing::secrets().1,
        Store::open(dir.path().join("bowerbird.db"), &[TABLES]).unwrap(),
        Arc::new(|| None),
    );
    let bus = EventBus::default();
    let mut registry = Registry::default();
    bowerbird_indexers::register(&mut registry, &Arc::new(indexers), &bus, 10).unwrap();
    (registry, bus, dir)
}

async fn call(registry: &Registry, input: Value) -> Value {
    let context = CallContext {
        caller: Caller::User(UserId::generate()),
    };
    match registry.call(context, "indexer_test", input).await {
        Ok(answer) => answer,
        Err(error) => panic!("{}", serde_json::to_string(&error).unwrap()),
    }
}

fn fixtures(script: &str) -> Vec<(String, Value)> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("scripts/{script}/fixtures"));
    let mut cases: Vec<_> = std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|e| e == "json"))
        .collect();
    cases.sort();
    cases
        .into_iter()
        .map(|path| {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            let fixture = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
            (name, fixture)
        })
        .collect()
}

/// `parse` of a script with no header but `parse` and `feed_request`, on one made-up page.
async fn parse_with(registry: &Registry, source: &str) -> Value {
    let answer = call(
        registry,
        json!({
            "script": { "source": format!("fn feed_request(feed) {{ () }}\n{source}") },
            "responses": [{ "function": "feed_request", "response": {
                "status": 200, "url": "https://site.example/feed", "headers": {},
                "body": "{}", "state": null,
            }}],
        }),
    )
    .await;
    answer["responses"][0]["yields"].clone()
}

#[tokio::test]
async fn an_unsaved_script_yields_every_built_in_fixture() {
    let (registry, _bus, _dir) = registry();
    for (id, script) in built_in() {
        let cases = fixtures(id.as_str());
        let responses: Vec<&Value> = cases.iter().map(|(_, fixture)| fixture).collect();
        let answer = call(
            &registry,
            json!({ "script": script, "responses": responses }),
        )
        .await;
        assert!(answer.get("errors").is_none(), "{id}: {answer}");
        for (index, (name, fixture)) in cases.iter().enumerate() {
            let tested = &answer["responses"][index];
            assert_eq!(tested["function"], fixture["function"], "{id}/{name}");
            assert_eq!(tested["yields"], fixture["yields"], "{id}/{name}");
        }
    }
    // A saved script, through the Indexer using it.
    let cases = fixtures("tracker_three");
    let responses: Vec<&Value> = cases.iter().map(|(_, fixture)| fixture).collect();
    let answer = call(
        &registry,
        json!({ "indexer_id": "alpha", "responses": responses }),
    )
    .await;
    for (index, (name, fixture)) in cases.iter().enumerate() {
        assert_eq!(
            answer["responses"][index]["yields"], fixture["yields"],
            "alpha/{name}"
        );
    }
}

#[tokio::test]
async fn a_script_missing_parse_answers_why_and_runs_nothing() {
    let (registry, _bus, _dir) = registry();
    let answer = call(
        &registry,
        json!({
            "script": { "hosts": ["https://site.example"], "source": "fn feed_request(feed) { () }" },
            "responses": [{ "function": "feed_request", "response": {
                "status": 200, "url": "https://site.example/", "headers": {}, "body": "",
            }}],
        }),
    )
    .await;
    assert_eq!(
        answer["errors"],
        json!([
            { "field": "hosts.0", "message": "a host name alone, e.g. api.tracker.example: no scheme, port, path or wildcard" },
            { "field": "source", "message": "define fn parse(input)" },
        ])
    );
    assert!(answer.get("responses").is_none(), "{answer}");
}

#[tokio::test]
async fn a_script_s_own_error_comes_back_with_its_line() {
    let (registry, _bus, _dir) = registry();
    let thrown = parse_with(
        &registry,
        "fn parse(response) {\n    let page = #{};\n    page.listings.len()\n}",
    )
    .await;
    assert_eq!(thrown["error"]["kind"], "runtime", "{thrown}");
    // Line 1 is `feed_request`.
    assert_eq!(thrown["error"]["line"], 4, "{thrown}");

    let typed = parse_with(
        &registry,
        "fn parse(response) { throw changed(\"no table\") }",
    )
    .await;
    assert_eq!(typed, json!({ "failure": "changed" }));

    let misspelled = parse_with(
        &registry,
        "fn parse(response) { #{ listings: [#{ name: \"A\", seeder: 1 }] } }",
    )
    .await;
    assert_eq!(misspelled["error"]["kind"], "output", "{misspelled}");
}

#[tokio::test]
async fn an_unsaved_script_stops_at_the_operation_limit() {
    let (registry, _bus, _dir) = registry();
    let yields = parse_with(&registry, "fn parse(response) { loop { } }").await;
    assert_eq!(yields["error"]["kind"], "limit", "{yields}");
}

#[tokio::test]
async fn a_login_request_off_the_hosts_is_an_error() {
    let (registry, _bus, _dir) = registry();
    let source = "fn feed_request(feed) { () }\nfn parse(response) { #{ listings: [] } }\n\
         fn login(sign_in) { #{ url: \"https://elsewhere.example/login.php\" } }";
    let answer = call(
        &registry,
        json!({
            "script": { "sign_in": ["form"], "hosts": ["site.example"], "source": source },
            "responses": [{ "function": "login", "response": {
                "status": 200, "url": "https://site.example/", "headers": {}, "body": "",
            }}],
        }),
    )
    .await;
    let error = &answer["responses"][0]["yields"]["error"];
    assert_eq!(
        error["message"], "the script asked for elsewhere.example, which is not one of its hosts",
        "{answer}"
    );
}
