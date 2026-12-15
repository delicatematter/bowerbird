//! `docs/tracker-scripts.md`, followed step by step: every example block is sent to the
//! operation its step names, against a site of the test's own, so the page cannot drift
//! from what Bowerbird does.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::routing::get;
use bowerbird_core::{CallContext, Caller};
use serde_json::{Value, json};

const PAGE: &str = include_str!("../../../docs/tracker-scripts.md");

/// The page's own address for the site, which a live step swaps for the test's site.
const SITE: &str = "https://tracker.example/";

/// The fenced block after `<!-- example: <label> -->`.
fn block(label: &str) -> &'static str {
    let marker = format!("<!-- example: {label} -->\n");
    assert_eq!(
        PAGE.matches(&marker).count(),
        1,
        "one block labeled {label}"
    );
    let start = PAGE.find(&marker).expect("the page has the block") + marker.len();
    let fenced = &PAGE[start..];
    let body = &fenced[fenced.find('\n').expect("a fence line") + 1..];
    &body[..body.find("\n```").expect("a closing fence") + 1]
}

/// A JSON block with `SCRIPT` filled in and the site at `site`.
fn input(label: &str, script: &Value, site: &str) -> Value {
    let text = block(label)
        .replace("SCRIPT", &script.to_string())
        .replace(SITE, site);
    serde_json::from_str(&text).unwrap_or_else(|error| panic!("{label}: {error}"))
}

/// Whether `answer` holds everything `shown` does; a list holds as many entries.
fn holds(answer: &Value, shown: &Value) -> bool {
    match (answer, shown) {
        (Value::Object(answer), Value::Object(shown)) => shown
            .iter()
            .all(|(key, value)| answer.get(key).is_some_and(|a| holds(a, value))),
        (Value::Array(answer), Value::Array(shown)) => {
            answer.len() == shown.len() && answer.iter().zip(shown).all(|(a, s)| holds(a, s))
        }
        _ => answer == shown,
    }
}

async fn call(app: &crate::App, name: &str, input: Value) -> Value {
    let context = CallContext {
        caller: Caller::User(bowerbird_core::id::UserId::generate()),
    };
    match app.registry.call(context, name, input).await {
        Ok(answer) => answer,
        Err(error) => panic!("{name}: {error:?}"),
    }
}

#[tokio::test]
async fn the_page_adds_a_working_tracker() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = crate::app_in(dir.path());

    // 1. The built-in scripts it names as worked examples.
    for built_in in ["tracker_three", "tracker_one"] {
        let contract = call(
            &app,
            "tracker_script_contract",
            json!({"built_in": built_in}),
        )
        .await;
        let listed = contract["built_in"].as_array().expect("built_in");
        assert!(
            listed
                .iter()
                .any(|s| s["id"] == built_in && s["yaml"].is_string()),
            "{built_in}"
        );
    }

    // 2. and 3. The script on step 3's Feed page.
    let script: Value = serde_saphyr::from_str(block("script")).expect("the script is YAML");
    let recorded = input("indexer_test recorded", &script, SITE);
    let answer = call(&app, "indexer_test", recorded.clone()).await;
    let shown = input("indexer_test recorded answer", &script, SITE);
    assert!(holds(&answer, &shown), "{answer:#}");

    // 4. The Secret, before the live test can name it.
    let secrets = input("settings_save secrets", &script, SITE);
    let saved = call(&app, "settings_save", secrets.clone()).await;
    assert_eq!(saved["errors"], json!([]), "{saved}");

    // 5. Live, against a site serving the recorded page to the key set.
    let body = recorded["responses"][0]["response"]["body"]
        .as_str()
        .expect("a body");
    let key = secrets["secrets"]["tracker.example.access.api_key"]
        .as_str()
        .expect("the key");
    let (url, _) = stand_in(body.to_owned(), key.to_owned()).await;
    let live = call(
        &app,
        "indexer_test",
        input("indexer_test live", &script, &url),
    )
    .await;
    assert!(live.get("errors").is_none(), "{live}");
    assert_eq!(live["releases"].as_array().map(Vec::len), Some(2), "{live}");
    let kept = call(
        &app,
        "indexer_response",
        input("indexer_response", &script, &url),
    )
    .await;
    let request = kept["responses"][0]["request"].to_string();
    assert!(request.contains("⟦access:api_key⟧"), "{request}");
    assert!(!request.contains(key), "{request}");

    // 6. Saved.
    let saved = call(&app, "settings_save", input("settings_save", &script, &url)).await;
    assert_eq!(saved["errors"], json!([]), "{saved}");
    let listed = call(&app, "tracker_list", json!({})).await;
    let added = (listed["scripts"].as_array().expect("scripts").iter())
        .find(|s| s["id"] == "example")
        .expect("the script is listed");
    assert_eq!(added["origin"], "added", "{added}");

    // 7. The first Feed poll.
    let started = call(&app, "schedule_run", input("schedule_run", &script, &url)).await;
    let run = crate::ended(&app, &started).await;
    assert_eq!(run["failed"], false, "{run}");
    let feeds = call(&app, "feed_list", json!({})).await;
    let shown = input("feed_list answer", &script, &url);
    assert!(holds(&feeds, &shown), "{feeds:#}");
}

/// #1523: a Tracker switched off keeps its item and Secret, is listed, and is never called;
/// switched on again it is polled with nothing typed again.
#[tokio::test]
async fn a_tracker_switched_off_is_never_called_and_on_again_is() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = crate::app_in(dir.path());
    let script: Value = serde_saphyr::from_str(block("script")).expect("the script is YAML");
    let recorded = input("indexer_test recorded", &script, SITE);
    let secrets = input("settings_save secrets", &script, SITE);
    let saved = call(&app, "settings_save", secrets.clone()).await;
    assert_eq!(saved["errors"], json!([]), "{saved}");
    let body = recorded["responses"][0]["response"]["body"].as_str();
    let key = secrets["secrets"]["tracker.example.access.api_key"].as_str();
    let (url, asked) = stand_in(
        body.expect("a body").to_owned(),
        key.expect("the key").to_owned(),
    )
    .await;
    let mut save = input("settings_save", &script, &url);
    let switch = async |save: &mut Value, on: bool| {
        save["config"][1]["item"]["on"] = json!(on);
        let saved = call(&app, "settings_save", save.clone()).await;
        assert_eq!(saved["errors"], json!([]), "{saved}");
    };
    let poll = input("schedule_run", &script, &url);

    switch(&mut save, false).await;
    let started = call(&app, "schedule_run", poll.clone()).await;
    let run = crate::ended(&app, &started).await;
    assert_eq!(run["failed"], false, "{run}");
    assert!(asked.lock().expect("not poisoned").is_empty());
    let listed = call(&app, "tracker_list", json!({})).await;
    assert_eq!(listed["trackers"][0]["id"], "example", "{listed}");
    // Pages name a Tracker by its script's site name.
    assert_eq!(listed["trackers"][0]["name"], "Example Tracker", "{listed}");
    let feeds = call(&app, "feed_list", json!({})).await;
    assert_eq!(feeds["feeds"], json!([]), "{feeds}");

    switch(&mut save, true).await;
    let started = call(&app, "schedule_run", poll).await;
    let run = crate::ended(&app, &started).await;
    assert_eq!(run["failed"], false, "{run}");
    assert_eq!(asked.lock().expect("not poisoned").len(), 1);
}

/// The sign-in section: its `login` on a page with a CAPTCHA, and on the redirect a good
/// sign-in answers.
#[tokio::test]
async fn the_pages_login_throws_challenge_on_a_captcha() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = crate::app_in(dir.path());
    let mut script: Value = serde_saphyr::from_str(block("script")).expect("the script is YAML");
    script["sign_in"] = json!(["form"]);
    script["session_cookie"] = json!("sid");
    let source = format!(
        "{}\n{}",
        script["source"].as_str().expect("source"),
        block("login")
    );
    script["source"] = json!(source);
    let answer = |status: u16, body: &str| {
        json!({"function": "login", "response": {
            "status": status, "url": format!("{SITE}login"), "headers": {}, "body": body,
            "state": null,
        }})
    };
    let tested = call(
        &app,
        "indexer_test",
        json!({"script": script, "responses": [
            answer(200, r#"<form><div id="captcha"></div></form>"#),
            answer(302, ""),
        ]}),
    )
    .await;
    assert!(tested.get("errors").is_none(), "{tested}");
    assert_eq!(
        tested["responses"][0]["yields"],
        json!({"failure": "challenge"})
    );
    assert_eq!(tested["responses"][1]["yields"], json!({"request": null}));
}

/// The page's site: step 3's Feed page for the key step 4 sets, 401 for any other. It keeps
/// the query of every call it answers.
async fn stand_in(body: String, key: String) -> (String, Arc<Mutex<Vec<String>>>) {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&asked);
    let torrents = move |headers: HeaderMap, uri: Uri| async move {
        if headers.get("x-api-key").and_then(|v| v.to_str().ok()) != Some(key.as_str()) {
            return (StatusCode::UNAUTHORIZED, String::new());
        }
        let query = uri.query().unwrap_or_default().to_owned();
        kept.lock().expect("not poisoned").push(query);
        (StatusCode::OK, body.clone())
    };
    let app = Router::new().route("/api/torrents", get(torrents));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("a port");
    let url = format!("http://{}/", listener.local_addr().expect("its address"));
    tokio::spawn(async move { axum::serve(listener, app).await });
    (url, asked)
}

/// Polls `check` until it answers, failing after 30 seconds.
async fn until<T>(what: &str, mut check: impl AsyncFnMut() -> Option<T>) -> T {
    let mut every = tokio::time::interval(Duration::from_millis(50));
    let found = tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            every.tick().await;
            if let Some(done) = check().await {
                return done;
            }
        }
    });
    found.await.unwrap_or_else(|_| panic!("{what}"))
}

/// #917's "Done when": an agent with only a Token adds a Tracker for a site Bowerbird ships
/// no script for, through MCP alone, and a Want is searched on it.
#[tokio::test]
async fn an_agent_adds_a_tracker_through_mcp_and_a_want_is_searched_on_it() {
    use crate::test_router::{AGENT, PUBLIC_URL_SETTING, router_of, session_of, token_of, tool};

    let dir = tempfile::tempdir().expect("temp dir");
    let state = dir.path().join("state");
    std::fs::create_dir_all(&state).expect("state folder");
    std::fs::write(
        state.join(bowerbird_settings::SETTINGS_FILE),
        PUBLIC_URL_SETTING,
    )
    .expect("settings");
    // Radarr knows the film; its title search (search_unknown.json) finds nothing.
    let recorded = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../bowerbird-radarr-metadata/tests/fixtures/recorded");
    let radarr = bowerbird_http::testing::replay(recorded, |call| {
        let file = if call.path.ends_with("/search") {
            "search_unknown.json"
        } else {
            "movie_438631.json"
        };
        bowerbird_http::testing::Answer::Recorded(file.to_owned(), StatusCode::OK)
    });
    let mut sources = crate::SourceConstants::default();
    sources.radarr.url = radarr.await.expect("replay");
    let app = crate::app_with_sources(dir.path(), sources);
    let engine = app.engine.clone();
    let (router, _) = router_of(app);
    let session = session_of(&router, "ada@example.com").await;
    let token = token_of(&router, &session).await;
    let mcp = async |name: &str, arguments: Value| {
        tool(&router, &token, name, arguments).await.expect(name)
    };

    // The contract, then the script tested on a recorded answer and live on the site.
    let contract = mcp("tracker_script_contract", json!({})).await;
    let functions = contract["functions"].to_string();
    for function in ["feed_request", "search_request", "parse"] {
        assert!(functions.contains(function), "{function}: {functions}");
    }
    let script: Value = serde_saphyr::from_str(block("script")).expect("the script is YAML");
    let recorded = input("indexer_test recorded", &script, SITE);
    let tested = mcp("indexer_test", recorded.clone()).await;
    let shown = input("indexer_test recorded answer", &script, SITE);
    assert!(holds(&tested, &shown), "{tested:#}");
    let secrets = input("settings_save secrets", &script, SITE);
    let saved = mcp("settings_save", secrets.clone()).await;
    assert_eq!(saved["errors"], json!([]), "{saved}");
    let body = recorded["responses"][0]["response"]["body"].as_str();
    let key = secrets["secrets"]["tracker.example.access.api_key"].as_str();
    let (url, asked) = stand_in(
        body.expect("a body").to_owned(),
        key.expect("the key").to_owned(),
    )
    .await;
    let live = mcp("indexer_test", input("indexer_test live", &script, &url)).await;
    assert_eq!(live["releases"].as_array().map(Vec::len), Some(2), "{live}");

    // Saved, and listed as added by the agent.
    let saved = mcp("settings_save", input("settings_save", &script, &url)).await;
    assert_eq!(saved["errors"], json!([]), "{saved}");
    let listed = mcp("tracker_list", json!({})).await;
    let added = (listed["scripts"].as_array().expect("scripts").iter())
        .find(|s| s["id"] == "example")
        .expect("the script is listed");
    assert_eq!(added["origin"], "added", "{added}");
    assert_eq!(added["by"], json!({"name": AGENT, "removed": false}));
    let trackers = listed["trackers"].as_array().expect("trackers");
    assert!(trackers.iter().any(|t| t["id"] == "example"), "{listed}");

    // A Want for a film, placeable, and matched by its TMDB id.
    let films = dir.path().join("films");
    std::fs::create_dir_all(&films).expect("films folder");
    let library =
        json!({"media_paths": [{"id": "films", "path": films, "placement": [{"kind": "film"}]}]});
    let saved = mcp(
        "settings_save",
        json!({"config": [{"kind": "library", "id": "library", "item": library}]}),
    )
    .await;
    assert_eq!(saved["errors"], json!([]), "{saved}");
    let want = mcp(
        "want_add",
        json!({"kind": "film", "name": "Made Up Film", "ids": {"tmdb_id": 438631}}),
    )
    .await;
    let want_id = want["id"].clone();
    let matched = mcp("want_match", json!({"want_id": want_id, "tmdb_id": 438631})).await;
    let imdb_id = matched["want"]["title"]["ids"]["imdb_id"].as_str();
    let searched_for = format!("imdb={}&page=1", imdb_id.expect("an IMDb id"));

    // Searched on the site, under the Job the search started. Asked before the worker
    // starts: its first round searches the new Part itself, and want_search then leaves
    // out a Part a running Job holds (#1538).
    let searched = mcp("want_search", json!({ "want_id": want_id })).await;
    let job_id = searched["jobs"][0]["id"].clone();
    assert!(job_id.is_string(), "{searched}");
    engine.start();
    until("the site is searched for the Want", async || {
        let asked = asked.lock().expect("not poisoned");
        asked.contains(&searched_for).then_some(())
    })
    .await;
    let step = until("the Job has read the site", async || {
        let job = mcp("job_get", json!({ "job_id": job_id })).await;
        let steps = job["steps"].as_array()?.clone();
        steps
            .into_iter()
            .find(|step| step["detail"]["name"] == "searched")
    })
    .await;
    assert_eq!(step["detail"]["indexer_ids"], json!(["example"]), "{step}");
    assert_eq!(step["detail"]["releases"], 2, "{step}");
}
