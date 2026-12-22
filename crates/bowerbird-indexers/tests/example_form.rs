//! The made-up `example-form` Adapter's sign-in, which opens with the password's POST: a connection that
//! drops once it has the post spends the attempt; one never made gives it back. It signs
//! in only when the site sets `pass`.
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]
#![allow(clippy::disallowed_methods, reason = "the test reads its fixtures")]

use crate::common;

use std::sync::{Arc, Mutex};

use axum::Router;
use axum::http::{Method, StatusCode, Uri};
use axum::response::{AppendHeaders, IntoResponse};
use bowerbird_core::id::IndexerId;
use bowerbird_core::plugin::{IndexerProtocol, SearchQuery};
use bowerbird_core::{Language, OperationError};
use serde_json::{Value, json};

fn fixture(case: &str) -> Value {
    let path = format!(
        "{}/adapters/example-form/fixtures/{case}.json",
        env!("CARGO_MANIFEST_DIR")
    );
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn body(case: &str) -> String {
    fixture(case)["response"]["body"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// A site answering as a live one did (#1056): the POST redirects to `index.php` and sets
/// `cookies`, made-up values under the real names. What it was asked comes back.
async fn site(
    cookies: &'static [&'static str],
    page: &'static str,
) -> (String, Arc<Mutex<Vec<(Method, String)>>>) {
    let asked: Arc<Mutex<Vec<(Method, String)>>> = Arc::default();
    let seen = Arc::clone(&asked);
    let app = Router::new().fallback(move |method: Method, uri: Uri| async move {
        seen.lock()
            .unwrap()
            .push((method.clone(), uri.path().to_owned()));
        match (method, uri.path()) {
            (Method::POST, "/login.php") => {
                let set = cookies.iter().map(|cookie| ("set-cookie", *cookie));
                let headers: Vec<_> = std::iter::once(("location", "index.php"))
                    .chain(set)
                    .collect();
                (StatusCode::FOUND, AppendHeaders(headers)).into_response()
            }
            (Method::GET, "/index.php") => body("login-signed-in").into_response(),
            // Every list page carries the account's key (`link_access`).
            (Method::GET, "/torrents.php") => {
                let link = "<a href=\"torrents.php?action=download&id=1&key=made-up-key\"></a>";
                format!("{}{link}", body(page)).into_response()
            }
            _ => StatusCode::NOT_FOUND.into_response(),
        }
    });
    (common::serve(app).await, asked)
}

fn adapter_indexer(url: &str) -> (Arc<dyn IndexerProtocol>, tempfile::TempDir) {
    let id = IndexerId::new("alpha");
    let (indexers, dir) = common::indexers("example-form", &id, url);
    let adapter = indexers
        .adapter_indexer(&id, &indexers.get(&id).unwrap())
        .unwrap();
    (Arc::new(adapter), dir)
}

async fn search(url: &str, calls: usize) -> Vec<OperationError> {
    let id = IndexerId::new("alpha");
    let (indexers, _dir) = common::indexers("example-form", &id, url);
    let adapter = indexers
        .adapter_indexer(&id, &indexers.get(&id).unwrap())
        .unwrap();
    let query: SearchQuery = serde_json::from_value(json!({
        "kind": "film", "name": "Ahdepviimuc", "year": 2023, "ids": {},
    }))
    .unwrap();
    let mut errors = Vec::new();
    for _ in 0..calls {
        errors.push(adapter.search_releases(&query, false).await.unwrap_err());
    }
    errors
}

/// The site never answered, so nothing holds: each search posts again.
#[tokio::test]
async fn a_post_the_connection_drops_on_is_posted_again_at_the_next_search() {
    let asked: Arc<Mutex<Vec<(Method, String)>>> = Arc::default();
    let site = Arc::clone(&asked);
    let app = Router::new().fallback(move |method: Method, uri: Uri| async move {
        site.lock().unwrap().push((method, uri.path().to_owned()));
        common::drop_connection()
    });
    search(&common::serve(app).await, 2).await;
    assert_eq!(
        *asked.lock().unwrap(),
        vec![(Method::POST, "/login.php".to_owned()); 2]
    );
}

#[tokio::test]
async fn a_post_that_never_connects_is_given_back() {
    let address = bowerbird_http::testing::REFUSING;
    let url = format!("http://{address}/");
    // One more than the day's sign-ins, each tried: none counted, none held.
    let errors = search(&url, bowerbird_indexers::SIGN_INS_PER_DAY as usize + 1).await;
    for error in &errors {
        let hint = error.hint.as_deref().unwrap_or_default();
        assert!(hint.contains("nothing listens"), "{errors:?}");
    }
}

#[tokio::test]
async fn a_sign_in_that_sets_pass_reads_the_feed() {
    let (url, asked) = site(
        &[
            "PHPSESSID=made-up-session-0123; path=/",
            "nick=made-up-nick; path=/",
            "nyelv=en; path=/",
            "pass=made-up-pass-0123456789; path=/",
        ],
        "feed",
    )
    .await;
    let (indexer, _dir) = adapter_indexer(&url);
    let page = indexer.feed_page(None).await.unwrap();
    assert_eq!(page.releases.len(), 3, "the Feed");
    let steps: Vec<String> = (asked.lock().unwrap().iter())
        .map(|(method, path)| format!("{method} {path}"))
        .collect();
    assert_eq!(
        steps,
        ["POST /login.php", "GET /index.php", "GET /torrents.php"]
    );
}

#[tokio::test]
async fn a_sign_in_that_sets_no_pass_is_held_and_never_posted_again() {
    let (url, asked) = site(&["PHPSESSID=made-up-session-0123; path=/"], "feed").await;
    let (indexer, _dir) = adapter_indexer(&url);
    for _ in 0..2 {
        let refused = indexer.feed_page(None).await.unwrap_err();
        assert_eq!(refused.message, "signed out: the site set no pass cookie");
    }
    let posts = (asked.lock().unwrap().iter())
        .filter(|(method, _)| method == Method::POST)
        .count();
    assert_eq!(posts, 1);
}

/// BEHAVIORS.md 4.50 (#1781): a Release from a `_hun` category is in Hungarian; one from the
/// original-audio category carries no language.
#[tokio::test]
async fn a_hun_category_carries_hungarian_to_the_release() {
    let (url, _) = site(&["pass=made-up-pass-0123456789; path=/"], "search-dubbed").await;
    let id = IndexerId::new("alpha");
    let (indexers, _dir) = common::indexers("example-form", &id, &url);
    let adapter = indexers
        .adapter_indexer(&id, &indexers.get(&id).unwrap())
        .unwrap();
    let query: SearchQuery = serde_json::from_value(json!({
        "kind": "film", "name": "Made Up Film", "year": 2024, "ids": {},
    }))
    .unwrap();
    let found = adapter.search_releases(&query, false).await.unwrap();
    let languages: Vec<(&str, Option<Language>)> = (found.releases.iter())
        .map(|release| (release.name.as_str(), release.category_language))
        .collect();
    assert_eq!(
        languages,
        [
            (
                "Made.Up.Film.2024.1080p.WEB-DL.H264-NOONE",
                Some(Language::Hungarian)
            ),
            ("Made.Up.Film.2024.1080p.BluRay.x264-NOONE", None),
            (
                "Made.Up.Film.2024.1080p.WEB-DL.ENG.H264-NOONE",
                Some(Language::Hungarian)
            ),
        ]
    );
}

/// #1856: the Search terms are the words the site is asked, read with no request sent.
#[tokio::test]
async fn the_search_terms_are_the_words_sent() {
    let (indexer, _dir) = adapter_indexer("https://form.example/");
    let episode: SearchQuery = serde_json::from_value(json!({
        "kind": "show", "name": "Made Up Show", "year": 2026, "ids": { "tvdb_id": 1 },
        "season": 1, "number": 7,
    }))
    .unwrap();
    let film: SearchQuery = serde_json::from_value(json!({
        "kind": "film", "name": "Made Up Film", "year": 2024, "ids": { "imdb_id": "tt0000001" },
    }))
    .unwrap();
    assert_eq!(
        indexer.search_terms(&episode).await.as_deref(),
        Some("Made Up Show S01E07")
    );
    assert_eq!(
        indexer.search_terms(&film).await.as_deref(),
        Some("tt0000001")
    );
}

/// BEHAVIORS.md 4.12: the site marks Hungarian only as an added dub, on every Release it lists,
/// whatever its category.
#[tokio::test]
async fn every_release_carries_hungarian_as_the_added_dub() {
    let (url, _) = site(&["pass=made-up-pass-0123456789; path=/"], "search-dubbed").await;
    let id = IndexerId::new("alpha");
    let (indexers, _dir) = common::indexers("example-form", &id, &url);
    let adapter = indexers
        .adapter_indexer(&id, &indexers.get(&id).unwrap())
        .unwrap();
    let query: SearchQuery = serde_json::from_value(json!({
        "kind": "film", "name": "Made Up Film", "year": 2024, "ids": {},
    }))
    .unwrap();
    let found = adapter.search_releases(&query, false).await.unwrap();
    assert_eq!(found.releases.len(), 3);
    for release in found.releases {
        assert_eq!(
            release.added_dub,
            Some(Language::Hungarian),
            "{}",
            release.name
        );
    }
}
