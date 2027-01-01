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
use bowerbird_indexers::{Adapter, Adapters, Indexers, Tracker, shipped};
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
          #{ name: "Lantern.Harbor.2022.720p.WEB-DL-GRP", link: "https://127.0.0.1/dl/2",
             published_at: "2024-12-06T18:43:40Z" },
      ] }
  }
"#;

/// The operations over Tracker `form` (on `example-form`), the shipped Adapters as a start places
/// them, and `half`.
fn registry() -> (Registry, TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let indexer: Tracker = serde_json::from_value(json!({
        "adapter": "example-form", "url": "https://tracker.example/",
    }))
    .unwrap();
    let mut host = ScriptHost::new(ScriptLimits::default());
    bowerbird_indexers::register_host_functions(host.engine_mut());
    let mut adapters = shipped().clone();
    adapters.insert(
        AdapterId::new("half"),
        serde_saphyr::from_str(HALF_DROPPED).unwrap(),
    );
    let indexers = Indexers::new(
        watch::channel(Arc::new(BTreeMap::from([(
            IndexerId::new("form"),
            indexer,
        )])))
        .1,
        Adapters::new(watch::channel(Arc::new(adapters)).1),
        Arc::new(host),
        HttpClient::new().unwrap(),
        bowerbird_secrets::testing::secrets().1,
        Store::open(
            dir.path().join("bowerbird.db"),
            &[bowerbird_indexers::TABLES, bowerbird_auth::TABLES],
        )
        .unwrap(),
        Arc::new(|| None),
    );
    let mut registry = Registry::default();
    bowerbird_indexers::register(
        &mut registry,
        &Arc::new(indexers),
        &EventBus::default(),
        10,
        Arc::new(|_| Box::pin(async {})),
        bowerbird_settings::config::no_source(),
    )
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
async fn an_unsaved_adapter_yields_every_shipped_fixture() {
    let (registry, _dir) = registry();
    for (id, adapter) in shipped() {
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
    let cases = fixtures("example-form");
    let responses: Vec<&Value> = cases.iter().map(|(_, fixture)| fixture).collect();
    let answer = call(
        &registry,
        "adapter_check",
        json!({ "id": "example-form", "responses": responses }),
    )
    .await;
    for (index, (name, fixture)) in cases.iter().enumerate() {
        assert_eq!(
            answer["responses"][index]["yields"], fixture["yields"],
            "example-form/{name}"
        );
    }
}

#[tokio::test]
async fn every_shipped_adapter_passes_its_own_check() {
    let (registry, _dir) = registry();
    for id in shipped().keys() {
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

    let said = check_with(
        &registry,
        "fn parse(response) { throw signed_out(\"the key is off\") }",
    )
    .await;
    assert_eq!(said["responses"][0]["message"], "the key is off", "{said}");
    assert_eq!(
        said["problems"][0]["got"], "failure signed_out: the key is off",
        "{said}"
    );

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
    assert_eq!(answer["fixtures_run"], 1, "{answer}");
    let problem = &answer["problems"][0];
    assert_eq!(problem["at"], "fixture feed", "{answer}");
    assert_eq!(problem["fixture"], "feed", "{answer}");
    assert_eq!(problem["kind"], "expect", "{answer}");
    assert_eq!(problem["expected"], "at least 2 listings", "{answer}");
    assert_eq!(problem["got"], "1 listing, 1 of 2 dropped", "{answer}");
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
            .replace("127.0.0.1", "site.example")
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
async fn a_login_request_that_would_not_be_sent_is_an_error() {
    let (registry, _dir) = registry();
    for (request, message) in [
        (
            r#"#{ url: "https://elsewhere.example/login.php" }"#,
            "the adapter asked for https://elsewhere.example, which is not one of its hosts",
        ),
        (
            r#"#{ url: "https://site.example/login.php", headers: #{ Host: "a" } }"#,
            "the adapter's request sets a header Bowerbird sets itself",
        ),
    ] {
        let source = format!(
            "fn feed_request(feed) {{ () }}\nfn parse(response) {{ #{{ listings: [] }} }}\n\
             fn login(sign_in) {{ {request} }}"
        );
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
        assert_eq!(error["message"], message, "{answer}");
    }
}

/// Each request is built as a live call would build it, and refused for what sending it would
/// refuse.
#[tokio::test]
async fn a_request_is_built_and_checked_and_none_is_sent() {
    let (registry, _dir) = registry();
    let check = async |source: &str, requests: Value| {
        let adapter = json!({
            "url": "https://site.example/", "search": ["film"], "source": source,
            "variables": [{ "name": "api_key", "label": "API Key", "secret": true }],
            "categories": { "12": "film", "15": "show" },
        });
        let input = json!({ "adapter": adapter, "requests": requests });
        call(&registry, "adapter_check", input).await
    };
    let film = json!({ "kind": "film", "name": "Junbip", "year": 2021, "ids": {} });
    let good = "fn parse(response) { #{ listings: [] } }
        fn feed_request(feed) {
            #{ url: url(feed.url, \"new\", #{ page: feed.next, cat: feed.categories.len() }) }
        }
        fn search_request(query) {
            #{ url: url(query.url, \"find\", #{ q: query.name, cat: query.categories[0] }),
               headers: #{ key: access(\"api_key\") } }
        }";
    let answer = check(good, json!([{}, { "next": 2 }, { "query": film }])).await;
    assert_eq!(answer["passes"], true, "{answer}");
    let request = |index: usize| &answer["requests"][index]["yields"]["request"];
    assert_eq!(request(0)["url"], "https://site.example/new?cat=2");
    assert_eq!(request(1)["url"], "https://site.example/new?cat=2&page=2");
    assert_eq!(
        request(2)["url"],
        "https://site.example/find?cat=12&q=Junbip"
    );
    assert_eq!(request(2)["headers"]["key"], "⟦access:api_key⟧");

    let show = json!({ "kind": "show", "name": "Junbip", "ids": {}, "season": 1 });
    let answer = check(good, json!([{ "query": show }])).await;
    assert_eq!(answer["problems"][0]["at"], "request 0", "{answer}");
    assert_eq!(answer["problems"][0]["kind"], "output", "{answer}");

    for (case, body) in [
        ("not a request", "()"),
        ("a misspelled field", "#{ link: feed.url }"),
        (
            "a host not its own",
            "#{ url: \"https://elsewhere.example/\" }",
        ),
        ("two bodies", "#{ url: feed.url, body: \"a\", form: #{} }"),
        (
            "a key not declared",
            "#{ url: feed.url, form: #{ k: access(\"passkey\") } }",
        ),
        ("a thrown failure", "throw changed(\"no\")"),
        ("a name that is not there", "#{ url: feed_url }"),
    ] {
        let source = format!(
            "fn parse(response) {{ #{{ listings: [] }} }}\n\
             fn search_request(query) {{ () }}\nfn feed_request(feed) {{ {body} }}"
        );
        let answer = check(&source, json!([{}])).await;
        assert_eq!(answer["total"], 1, "{case}: {answer}");
    }
}
