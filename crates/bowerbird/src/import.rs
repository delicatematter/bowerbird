//! The Import from Radarr and Sonarr (BEHAVIORS.md 8.7), through the registry, against a
//! stand-in serving the hand-written answers of `bowerbird_compare::import` with their paths moved
//! into a temp folder.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use axum::http::{Method, StatusCode};
use axum::response::IntoResponse as _;
use bowerbird_core::{CallContext, Caller, Registry};
use bowerbird_http::testing::{Answer, Call, replay};
use serde_json::{Value, json};

use crate::App;

const KEY: &str = "made-up-arr-key-1427";

/// The roots the answers name; `movies` and `tv` are Media paths, the rest lie outside.
const ROOTS: [&str; 5] = ["movies", "tv", "animation", "standup", "documentaries"];

async fn call(registry: &Registry, name: &str, input: Value) -> Value {
    let context = CallContext {
        caller: Caller::User(bowerbird_core::id::UserId::generate()),
    };
    match registry.call(context, name, input).await {
        Ok(output) => output,
        Err(error) => panic!("{name}: {error:?}"),
    }
}

/// The answers under `dir/arr`, each root moved under `dir/media`; every file they name is
/// written there.
fn lay_out(dir: &Path) -> PathBuf {
    let from = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../bowerbird-compare/tests/fixtures/import/hand-written");
    let (arr, media) = (dir.join("arr"), dir.join("media"));
    for source in ["radarr", "sonarr"] {
        std::fs::create_dir_all(arr.join(source)).unwrap();
        for entry in std::fs::read_dir(from.join(source)).unwrap() {
            let entry = entry.unwrap();
            let mut text = std::fs::read_to_string(entry.path()).unwrap();
            for root in ROOTS {
                let moved = format!("\"{}/{root}", media.display());
                text = text.replace(&format!("\"/{root}"), &moved);
            }
            for path in file_paths(&serde_json::from_str(&text).unwrap()) {
                let path = Path::new(&path);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, b"video").unwrap();
            }
            std::fs::write(arr.join(source).join(entry.file_name()), text).unwrap();
        }
    }
    arr
}

/// Every `path` ending in `.mkv`, at any depth.
fn file_paths(value: &Value) -> Vec<String> {
    match value {
        Value::Object(fields) => fields
            .iter()
            .flat_map(|(key, value)| match value.as_str() {
                Some(path) if key == "path" && path.ends_with(".mkv") => vec![path.to_owned()],
                _ => file_paths(value),
            })
            .collect(),
        Value::Array(items) => items.iter().flat_map(file_paths).collect(),
        _ => Vec::new(),
    }
}

/// Serves `arr` as Radarr and Sonarr do, refusing a call without the key; each call's method
/// and path is kept.
async fn stand_in(arr: PathBuf, calls: Arc<Mutex<Vec<(Method, String)>>>) -> String {
    replay(arr, move |call: &Call| {
        calls
            .lock()
            .unwrap()
            .push((call.method.clone(), call.path.clone()));
        let key = call.headers.get("x-api-key").and_then(|k| k.to_str().ok());
        if key != Some(KEY) {
            return Answer::Made(StatusCode::UNAUTHORIZED.into_response());
        }
        let segments: Vec<&str> = call.path.split('/').collect();
        let ["", source, "api", "v3", endpoint] = segments.as_slice() else {
            return Answer::Made(StatusCode::NOT_FOUND.into_response());
        };
        let name = match call.query.get("seriesId") {
            Some(id) => format!("{source}/{endpoint}_{id}.json"),
            None => format!("{source}/{endpoint}.json"),
        };
        // Episodes are written for five of the eight shows; the rest have none.
        if call.query.contains_key("seriesId") && !call.is_recorded(&name) {
            return Answer::Made(axum::Json(json!([])).into_response());
        }
        Answer::Recorded(name, StatusCode::OK)
    })
    .await
    .unwrap()
}

/// Each file under `root` with its bytes and modified time.
fn snapshot(root: &Path) -> BTreeMap<PathBuf, (Vec<u8>, SystemTime)> {
    let mut found = BTreeMap::new();
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else {
                let modified = std::fs::metadata(&path).unwrap().modified().unwrap();
                found.insert(path.clone(), (std::fs::read(&path).unwrap(), modified));
            }
        }
    }
    found
}

/// The Library's Titles by `Name (Year)`.
async fn titles(registry: &Registry) -> BTreeMap<String, Value> {
    let listed = call(registry, "title_list", json!({"held": null, "limit": 100})).await;
    let items = listed["items"].as_array().unwrap();
    assert_eq!(listed["total"], items.len(), "one page");
    items
        .iter()
        .map(|summary| {
            let title = &summary["title"];
            let year = title["year"]
                .as_u64()
                .map_or(String::new(), |y| format!(" ({y})"));
            (
                format!("{}{year}", title["name"].as_str().unwrap()),
                summary.clone(),
            )
        })
        .collect()
}

async fn imported(registry: &Registry) -> Value {
    for _ in 0..1000 {
        let state = call(registry, "import_get", json!({})).await;
        if state["running"] == false {
            return state;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the import did not finish");
}

/// BEHAVIORS.md 8.7, after a scan guessed from the folder names: the films and shows come
/// in with their files where they lie, and the source's ids win over the scan's guesses.
/// Each monitored one held inside the Library is asked for; one held only outside is not,
/// and its files are counted, listed and left. One held but not monitored is
/// Locked. So is one whose quality profile has upgrades off, as asked here, which the Check counts (8.20). The read is GETs only, nothing on disk changes, and the key is kept nowhere.
#[tokio::test]
async fn an_import_brings_in_what_they_hold_and_changes_nothing_else() {
    let dir = tempfile::tempdir().unwrap();
    let arr = lay_out(dir.path());
    let calls = Arc::new(Mutex::new(Vec::new()));
    let url = stand_in(arr, Arc::clone(&calls)).await;
    let media = dir.path().join("media");
    let app: App = crate::app_in(dir.path());
    let registry = &app.registry;
    let saved = call(
        registry,
        "settings_save",
        json!({"config": [{"kind": "library", "id": "library", "item": {"media_paths": [
            {"id": "movies", "path": media.join("movies")},
            {"id": "tv", "path": media.join("tv")},
        ], "default_for_films": "movies", "default_for_shows": "tv"}}]}),
    )
    .await;
    assert_eq!(saved["errors"], json!([]), "{saved}");
    let before = snapshot(&media);

    app.engine.scan_library().await.unwrap();
    let guessed = titles(registry).await;
    let ids = &guessed["Flatmates"]["title"]["ids"];
    assert_eq!(ids["tvdb_id"], Value::Null, "{guessed:#?}");

    let input = json!({
        "radarr_url": format!("{url}/radarr"), "radarr_api_key": KEY,
        "sonarr_url": format!("{url}/sonarr"), "sonarr_api_key": KEY,
        "lock_never_upgraded": true,
    });
    let covered = async || {
        let found = call(registry, "import_check", input.clone()).await;
        ["radarr", "sonarr"].map(|source| found[source]["never_upgraded"].clone())
    };
    // Achmed is held only outside the Library, so it gets no Want.
    assert_eq!(covered().await, [0, 1], "Example Panel Show alone");
    let started = call(registry, "import_run", input.clone()).await;
    assert_eq!(started["running"], true, "{started}");
    let state = imported(registry).await;
    assert_eq!(state["error"], Value::Null, "{state}");
    assert_eq!(state["counts"]["files_outside"], 6, "{state}");
    let mut outside: Vec<String> = (state["outside"].as_array().unwrap().iter())
        .map(|path| path.as_str().unwrap().to_owned())
        .collect();
    outside.sort();
    let under = |root: &str, path: &str| media.join(root).join(path).display().to_string();
    assert_eq!(
        outside,
        [
            under(
                "animation",
                "Gulliver's Travels (1939)/Gulliver's Travels (1939).mkv"
            ),
            under(
                "animation",
                "The Adventures of Prince Achmed (1926)/The Adventures of Prince Achmed (1926).mkv"
            ),
            under(
                "documentaries",
                "Nanook of the North (1922)/Nanook of the North (1922).mkv"
            ),
            under(
                "standup",
                "Pat Placeholder: Nothing Up My Sleeve (2021)/Pat Placeholder: Nothing Up My Sleeve (2021).mkv"
            ),
            under(
                "standup",
                "Sam Sample: Live in Testville (2018)/Sam Sample: Live in Testville (2018).mkv"
            ),
            under(
                "standup",
                "Sam Sample: Live in Testville Again/Sam Sample: Live in Testville Again.mkv"
            ),
        ]
    );

    let titles = titles(registry).await;
    let named = |name: &str| titles.keys().filter(|key| key.starts_with(name)).count();
    assert_eq!(named("Flatmates"), 1, "{titles:#?}");
    let flatmates = &titles["Flatmates"]["title"];
    assert_eq!(
        (&flatmates["id"], &flatmates["ids"]["tvdb_id"]),
        (&guessed["Flatmates"]["title"]["id"], &json!(800_224)),
        "the scan's Title took Sonarr's ids"
    );
    assert_eq!(flatmates["locked"], true, "held, not monitored");
    assert_eq!(titles["Nosferatu (1922)"]["title"]["locked"], true);
    let panel = &titles["Example Panel Show"];
    assert_eq!(
        (&panel["title"]["locked"], &panel["title"]["profile_id"]),
        (&json!(true), &json!("any")),
        "upgrades off there: {panel}"
    );
    assert_ne!(panel["want_state"], Value::Null, "monitored: asked for");
    assert_eq!(covered().await, [0, 0], "decided once imported");
    let film = |name: &str| (&titles[name]["held"], &titles[name]["want_state"]);
    assert_eq!(
        film("Metropolis (1927)").0,
        &json!(true),
        "held where it lies"
    );
    assert_ne!(
        film("Metropolis (1927)").1,
        &Value::Null,
        "monitored: asked for"
    );
    let charade = film("Charade (1963)");
    assert_eq!(charade.0, &json!(false), "monitored, held nowhere");
    assert_ne!(charade.1, &Value::Null, "asked for");
    for held_outside in [
        "The Adventures of Prince Achmed (1926)",
        "Sam Sample: Live in Testville (2018)",
    ] {
        let summary = titles.get(held_outside);
        let want_state = summary.map_or(&Value::Null, |s| &s["want_state"]);
        assert_eq!(want_state, &Value::Null, "{held_outside}: never asked for");
    }
    let metropolis_id = &titles["Metropolis (1927)"]["title"]["id"];
    let got = call(registry, "title_get", json!({"title_id": metropolis_id})).await;
    let files: Vec<&Value> = got["media_files"].as_array().unwrap().iter().collect();
    assert_eq!(files.len(), 1, "{got}");
    assert_eq!(
        files[0]["path"], "Metropolis (1927)/Metropolis (1927).mkv",
        "{got}"
    );

    let asked = calls.lock().unwrap().clone();
    assert!(!asked.is_empty());
    assert!(
        asked.iter().all(|(method, _)| method == Method::GET),
        "{asked:?}"
    );
    assert_eq!(snapshot(&media), before, "nothing on disk changed");
    assert!(!state.to_string().contains(KEY));
    let secrets = call(registry, "secret_list", json!({})).await;
    assert!(!secrets.to_string().contains("compare."), "{secrets}");
    for path in snapshot(dir.path()).into_keys() {
        if path.starts_with(dir.path().join("arr")) || path.starts_with(&media) {
            continue;
        }
        let bytes = std::fs::read(&path).unwrap();
        let held = bytes.windows(KEY.len()).any(|w| w == KEY.as_bytes());
        assert!(!held, "{} holds the key", path.display());
    }
}

/// Setup's First scan step shows what is missing here beside what Radarr and Sonarr have files
/// for (8.12): a file gone from its Media path, and files under none.
#[tokio::test]
async fn after_an_import_each_media_path_says_what_they_have_and_what_is_found_and_missing() {
    let dir = tempfile::tempdir().unwrap();
    let arr = lay_out(dir.path());
    let url = stand_in(arr, Arc::default()).await;
    let media = dir.path().join("media");
    let app: App = crate::app_in(dir.path());
    let registry = &app.registry;
    let saved = call(
        registry,
        "settings_save",
        json!({"config": [{"kind": "library", "id": "library", "item": {"media_paths": [
            {"id": "movies", "path": media.join("movies")},
            {"id": "tv", "path": media.join("tv")},
        ], "default_for_films": "movies", "default_for_shows": "tv"}}]}),
    )
    .await;
    assert_eq!(saved["errors"], json!([]), "{saved}");
    let gone = media.join("movies/Metropolis (1927)/Metropolis (1927).mkv");
    bowerbird_core::confined::remove_file(&media, &gone).unwrap();
    app.engine.scan_library().await.unwrap();
    let before = call(registry, "import_get", json!({})).await;
    assert_eq!(before["compared"], Value::Null, "nothing imported yet");

    let input = json!({
        "radarr_url": format!("{url}/radarr"), "radarr_api_key": KEY,
        "sonarr_url": format!("{url}/sonarr"), "sonarr_api_key": KEY,
    });
    call(registry, "import_run", input).await;
    let state = imported(registry).await;
    let compared = &state["compared"];
    assert_eq!(
        compared["not_matched"], 11,
        "no metadata source answers: {compared}"
    );
    assert_eq!(
        compared["media_paths"],
        json!([
            {"media_path_id": null, "theirs": 6, "found": 0, "missing": 0},
            {"media_path_id": "movies", "theirs": 5, "found": 4, "missing": 0},
            {"media_path_id": "tv", "theirs": 3, "found": 3, "missing": 0},
        ]),
        "the null row holds what lies under no Media path"
    );

    // Metropolis (1927), as its match leaves it.
    let matched = app.store.call(|connection| {
        let title_id: bowerbird_core::id::TitleId = connection.query_row(
            "SELECT id FROM title WHERE json_extract(body, '$.ids.tmdb_id') = 900002",
            [],
            |row| row.get(0),
        )?;
        bowerbird_wants::want::film_part(connection, &title_id)?;
        connection.execute(
            "UPDATE part SET body = json_set(body, '$.state', 'missing') WHERE title_id = ?1",
            [&title_id],
        )?;
        connection.execute(
            "UPDATE want SET body = json_set(body, '$.matched_at', '2026-01-01T00:00:00Z')
             WHERE title_id = ?1",
            [&title_id],
        )?;
        Ok::<_, bowerbird_core::store::StoreError>(())
    });
    matched.await.unwrap();
    let state = call(registry, "import_get", json!({})).await;
    let compared = &state["compared"];
    assert_eq!(
        (&compared["not_matched"], &compared["media_paths"][1]),
        (
            &json!(10),
            &json!({"media_path_id": "movies", "theirs": 5, "found": 4, "missing": 1})
        ),
    );
    let listed = call(registry, "want_list", json!({"missing": true})).await;
    let wants: Vec<_> = (listed["items"].as_array().unwrap().iter())
        .map(|want| (&want["title"]["name"], &want["state"]))
        .collect();
    assert_eq!(
        wants,
        [(&json!("Metropolis"), &json!("no_tracker"))],
        "{listed}"
    );
}

/// A page shows each refusal as it comes, led by its field: in words, not a parser's or an
/// HTTP client's.
#[tokio::test]
async fn a_check_refused_says_why_in_words() {
    let dir = tempfile::tempdir().unwrap();
    let arr = lay_out(dir.path());
    let url = stand_in(arr, Arc::default()).await;
    let app: App = crate::app_in(dir.path());
    let refused = |input: Value| {
        let context = CallContext {
            caller: Caller::User(bowerbird_core::id::UserId::generate()),
        };
        let registry = &app.registry;
        async move {
            let error = registry.call(context, "import_check", input).await;
            let error = error.err().map(|error| (error.kind, error.message));
            error.unwrap_or_else(|| panic!("import_check answered"))
        }
    };
    let invalid = bowerbird_core::ErrorKind::InvalidInput;
    let words = |message: &str| (invalid, message.to_owned());
    assert_eq!(
        refused(json!({})).await,
        words("give an address and API key for Radarr, Sonarr or both")
    );
    assert_eq!(
        refused(json!({"radarr_url": "radarr", "radarr_api_key": KEY})).await,
        words("radarr_url: an address starting http:// or https://")
    );
    assert_eq!(
        refused(json!({"radarr_url": "http://radarr:99999", "radarr_api_key": KEY})).await,
        words("radarr_url: not an address")
    );
    assert_eq!(
        refused(json!({"radarr_api_key": KEY})).await,
        words("radarr_url: required")
    );
    assert_eq!(
        refused(json!({"radarr_url": "http://radarr", "radarr_api_key": " "})).await,
        words("radarr_api_key: required")
    );
    let wrong_key = json!({"sonarr_url": format!("{url}/sonarr"), "sonarr_api_key": "wrong"});
    assert_eq!(refused(wrong_key).await, words("sonarr_api_key: refused"));
}
