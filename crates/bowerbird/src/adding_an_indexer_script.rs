//! `docs/indexer-scripts.md`, followed step by step: every example block is sent to the
//! operation its step names, against a site of the test's own, so the page cannot drift
//! from what Bowerbird does.

use axum::Router;
use axum::http::{HeaderMap, StatusCode, header};
use axum::routing::get;
use bowerbird_core::{CallContext, Caller};
use serde_json::{Value, json};

const PAGE: &str = include_str!("../../../docs/indexer-scripts.md");

/// The page's own address for the site, which a live step swaps for the test's site.
const SITE: &str = "https://tracker.example/";

/// The fenced block after `<!-- example: <label> -->`.
fn block(label: &str) -> &'static str {
    let marker = format!("<!-- example: {label} -->\n");
    assert_eq!(
        PAGE.matches(&marker).count(),
        1,
        "one block labelled {label}"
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

/// The page's site: step 3's Feed page for the key step 4 sets, 401 for any other.
async fn site(body: String, key: String) -> String {
    let torrents = move |headers: HeaderMap| async move {
        if headers.get("x-api-key").and_then(|v| v.to_str().ok()) != Some(key.as_str()) {
            return (
                StatusCode::UNAUTHORIZED,
                [(header::CONTENT_TYPE, "text/plain")],
                String::new(),
            );
        }
        (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "application/json")],
            body.clone(),
        )
    };
    let app = Router::new().route("/api/torrents", get(torrents));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("a port");
    let url = format!("http://{}/", listener.local_addr().expect("its address"));
    tokio::spawn(async move { axum::serve(listener, app).await });
    url
}

#[tokio::test]
async fn the_page_adds_a_working_indexer() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = crate::app_in(dir.path());

    // 1. The built-in scripts it names as worked examples.
    for built_in in ["tracker_three", "tracker_one"] {
        let contract = call(
            &app,
            "indexer_script_contract",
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
    let key = secrets["secrets"]["indexer.example.access.api_key"]
        .as_str()
        .expect("the key");
    let url = site(body.to_owned(), key.to_owned()).await;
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
    for step in ["settings_save script", "settings_save indexer"] {
        let saved = call(&app, "settings_save", input(step, &script, &url)).await;
        assert_eq!(saved["errors"], json!([]), "{step}: {saved}");
    }
    let listed = call(&app, "indexer_list", json!({})).await;
    let added = (listed["scripts"].as_array().expect("scripts").iter())
        .find(|s| s["id"] == "example")
        .expect("the script is listed");
    assert_eq!(added["origin"], "added", "{added}");

    // 7. The first Feed poll.
    let run = call(&app, "schedule_run", input("schedule_run", &script, &url)).await;
    assert_eq!(run["failed"], false, "{run}");
    let feeds = call(&app, "feed_list", json!({})).await;
    let shown = input("feed_list answer", &script, &url);
    assert!(holds(&feeds, &shown), "{feeds:#}");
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
