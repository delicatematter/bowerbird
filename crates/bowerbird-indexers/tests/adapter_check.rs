//! `adapter_check`: an Adapter, saved or not, runs on its fixtures and on responses it is
//! handed, on the host every saved one runs on, under its limits, with no network.
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]
#![allow(clippy::disallowed_methods, reason = "the test reads the fixtures")]

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use bowerbird_core::id::{AdapterId, IndexerId, UserId};
use bowerbird_core::store::Store;
use bowerbird_core::{CallContext, Caller, EventBus, Registry};
use bowerbird_http::HttpClient;
use bowerbird_indexers::script::{ScriptHost, ScriptLimits};
use bowerbird_indexers::{Adapter, Adapters, Indexers, TABLES, Tracker, built_in};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::sync::watch;

/// Gives one Listing on the site and one off it, which the Contract check drops.
const HALF_DROPPED: &str = r#"
source: |
  fn feed_request(feed) { #{ url: url(feed.url, "rss") } }
  fn parse(response) {
      #{ listings: [
          #{ name: "Lantern.Harbor.2022.1080p.WEB-DL-GRP", link: "https://site.example/dl/1",
             published_at: "2024-12-06T18:43:40Z" },
          #{ name: "Lantern.Harbor.2022.720p.WEB-DL-GRP", link: "https://elsewhere.example/dl/2",
             published_at: "2024-12-06T18:43:40Z" },
      ] }
  }
"#;

/// The operations over Tracker `alpha` (built-in `tracker_three`) and the added Adapter `half`.
fn registry() -> (Registry, TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let indexer: Tracker = serde_json::from_value(json!({
        "adapter": "tracker_three", "url": "https://tracker.example/",
    }))
    .unwrap();
    let mut host = ScriptHost::new(ScriptLimits::default());
    bowerbird_indexers::register_host_functions(host.engine_mut());
    let added: BTreeMap<AdapterId, Adapter> = BTreeMap::from([(
        AdapterId::new("half"),
        serde_saphyr::from_str(HALF_DROPPED).unwrap(),
    )]);
    let indexers = Indexers::new(
        watch::channel(Arc::new(BTreeMap::from([(IndexerId::new("alpha"), indexer)]))).1,
        Adapters::new(watch::channel(Arc::new(added)).1),
        Arc::new(host),
        HttpClient::new().unwrap(),
        bowerbird_secrets::testing::secrets().1,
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
    (registry, dir)
}

async fn call(registry: &Registry, name: &str, input: Value) -> Value {
    let context = CallContext {
        caller: Caller::User(UserId::generate()),
    };
    match registry.call(context, name, input).await {
        Ok(answer) => answer,
        Err(error) => panic!("{}", serde_json::to_string(&error).unwrap()),
    }
}

fn fixtures(adapter: &str) -> Vec<(String, Value)> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("adapters/{adapter}/fixtures"));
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

/// A Feed page the site answered, at `site.example`.
fn page() -> Value {
    json!({ "function": "feed_request", "response": {
        "status": 200, "url": "https://site.example/rss", "headers": {}, "body": "{}",
    }})
}

/// `parse` of an Adapter with no header but `parse` and `feed_request`, on one made-up page.
async fn check_with(registry: &Registry, source: &str) -> Value {
    call(
        registry,
        "adapter_check",
        json!({
            "adapter": { "source": format!("fn feed_request(feed) {{ () }}\n{source}") },
            "responses": [page()],
        }),
    )
    .await
}

async fn parse_with(registry: &Registry, source: &str) -> Value {
    check_with(registry, source).await["responses"][0]["yields"].clone()
}

#[tokio::test]
async fn an_unsaved_adapter_yields_every_built_in_fixture() {
    let (registry, _dir) = registry();
    for (id, adapter) in built_in() {
        let cases = fixtures(id.as_str());
        let responses: Vec<&Value> = cases.iter().map(|(_, fixture)| fixture).collect();
        let answer = call(
            &registry,
            "adapter_check",
            json!({ "adapter": adapter, "responses": responses }),
        )
        .await;
        for (index, (name, fixture)) in cases.iter().enumerate() {
            let tested = &answer["responses"][index];
            assert_eq!(tested["function"], fixture["function"], "{id}/{name}");
            assert_eq!(tested["yields"], fixture["yields"], "{id}/{name}");
        }
    }
    // A saved Adapter, by its id.
    let cases = fixtures("tracker_three");
    let responses: Vec<&Value> = cases.iter().map(|(_, fixture)| fixture).collect();
    let answer = call(
        &registry,
        "adapter_check",
        json!({ "id": "tracker_three", "responses": responses }),
    )
    .await;
    for (index, (name, fixture)) in cases.iter().enumerate() {
        assert_eq!(
            answer["responses"][index]["yields"], fixture["yields"],
            "tracker_three/{name}"
        );
    }
}

#[tokio::test]
async fn every_built_in_passes_its_own_check() {
    let (registry, _dir) = registry();
    for id in built_in().keys() {
        let answer = call(&registry, "adapter_check", json!({ "id": id })).await;
        assert_eq!(answer["problems"], json!([]), "{id}: {answer}");
        assert_eq!(answer["passes"], true, "{id}: {answer}");
    }
}

#[tokio::test]
async fn an_adapter_missing_parse_answers_why_and_runs_nothing() {
    let (registry, _dir) = registry();
    let answer = call(
        &registry,
        "adapter_check",
        json!({
            "adapter": { "hosts": ["https://site.example"], "source": "fn feed_request(feed) { () }" },
            "responses": [page()],
        }),
    )
    .await;
    assert_eq!(
        answer["problems"],
        json!([
            { "at": "header.hosts.0", "kind": "header", "message": "a host name alone, e.g. api.tracker.example: no scheme, port, path or wildcard" },
            { "at": "source", "kind": "missing_function", "message": "define fn parse(input)" },
        ])
    );
    assert_eq!(answer["total"], 2, "{answer}");
    assert!(answer.get("responses").is_none(), "{answer}");
}

#[tokio::test]
async fn an_adapter_s_own_error_comes_back_with_its_line() {
    let (registry, _dir) = registry();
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
async fn a_runtime_error_quotes_its_source_line() {
    let (registry, _dir) = registry();
    let answer = check_with(
        &registry,
        "fn parse(response) {\n    let page = #{};\n    page.listings.len()\n}",
    )
    .await;
    assert_eq!(answer["passes"], false, "{answer}");
    let problem = &answer["problems"][0];
    assert_eq!(problem["kind"], "runtime", "{answer}");
    assert!(
        problem["at"].as_str().unwrap().starts_with("source:4:"),
        "{answer}"
    );
    assert_eq!(problem["line"], "    page.listings.len()", "{answer}");
    assert!(
        problem["message"]
            .as_str()
            .unwrap()
            .starts_with("response 0: "),
        "says which response ran: {answer}"
    );

    let broken = check_with(&registry, "fn parse(response) {\n    let = 1;\n}").await;
    let problem = &broken["problems"][0];
    assert_eq!(problem["kind"], "syntax", "{broken}");
    assert_eq!(problem["line"], "    let = 1;", "{broken}");
}

#[tokio::test]
async fn a_fixture_that_yields_too_few_says_expected_and_got() {
    let (registry, _dir) = registry();
    let kept = call(
        &registry,
        "adapter_fixture_keep",
        json!({ "adapter": "half", "name": "feed", "expect": {"at_least": 2}, "from": {"response": page()} }),
    )
    .await;
    assert_eq!(kept["change"], "kept", "{kept}");

    let answer = call(&registry, "adapter_check", json!({ "id": "half" })).await;
    assert_eq!(answer["passes"], false, "{answer}");
    assert_eq!(answer["total"], 1, "{answer}");
    let problem = &answer["problems"][0];
    assert_eq!(problem["at"], "fixture feed", "{answer}");
    assert_eq!(problem["fixture"], "feed", "{answer}");
    assert_eq!(problem["kind"], "expect", "{answer}");
    assert_eq!(problem["expected"], "at least 2 Listings", "{answer}");
    assert_eq!(problem["got"], "1 Listing, 1 of 2 dropped", "{answer}");
    assert_eq!(problem["dropped"], json!({ "bad_link": 1 }), "{answer}");
    assert_eq!(problem["first_dropped"]["field"], "link", "{answer}");
    assert_eq!(problem["first_dropped"]["reason"], "bad_link", "{answer}");

    // Unsaved, in the saved one's place, on its fixtures.
    let mut fixed: Value =
        serde_json::to_value(serde_saphyr::from_str::<Adapter>(HALF_DROPPED).unwrap()).unwrap();
    fixed["source"] = json!(
        fixed["source"]
            .as_str()
            .unwrap()
            .replace("elsewhere", "site")
    );
    let answer = call(
        &registry,
        "adapter_check",
        json!({ "id": "half", "adapter": fixed }),
    )
    .await;
    assert_eq!(answer["passes"], true, "{answer}");
}

#[tokio::test]
async fn an_unsaved_adapter_stops_at_the_operation_limit() {
    let (registry, _dir) = registry();
    let yields = parse_with(&registry, "fn parse(response) { loop { } }").await;
    assert_eq!(yields["error"]["kind"], "limit", "{yields}");
}

#[tokio::test]
async fn a_login_request_off_the_hosts_is_an_error() {
    let (registry, _dir) = registry();
    let source = "fn feed_request(feed) { () }\nfn parse(response) { #{ listings: [] } }\n\
         fn login(sign_in) { #{ url: \"https://elsewhere.example/login.php\" } }";
    let answer = call(
        &registry,
        "adapter_check",
        json!({
            "adapter": { "sign_in": ["form"], "hosts": ["site.example"], "source": source },
            "responses": [{ "function": "login", "response": {
                "status": 200, "url": "https://site.example/", "headers": {}, "body": "",
            }}],
        }),
    )
    .await;
    let error = &answer["responses"][0]["yields"]["error"];
    assert_eq!(
        error["message"],
        "the Adapter asked for https://elsewhere.example, which is not one of its hosts",
        "{answer}"
    );
}
