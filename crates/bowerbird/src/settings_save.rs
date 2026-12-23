//! `settings_save` through the registry: settings and Config in one call, all or nothing.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use axum::extract::{Form, Query, State};
use axum::http::{StatusCode, header};
use axum::response::IntoResponse as _;
use axum::routing::{get, post};
use bowerbird_core::{CallContext, Caller};
use serde_json::{Value, json};
use tokio::sync::Notify;

fn start(dir: &Path) -> crate::App {
    crate::app_in(dir)
}

/// An Indexer on the shipped `example-form` Adapter, and the Secrets it names, to save with it.
fn form_tracker() -> (Value, Value) {
    let access = json!({"username": "tracker.ok.username", "password": "tracker.ok.password"});
    let indexer = json!({"kind": "tracker", "id": "ok", "item": {"adapter": "example-form", "url": "http://127.0.0.1:1/", "username": access["username"], "password": access["password"]}});
    let secrets = json!({"tracker.ok.username": "x", "tracker.ok.password": "x"});
    (indexer, secrets)
}

async fn call(app: &crate::App, name: &str, input: Value) -> Value {
    let context = CallContext {
        caller: Caller::User(bowerbird_core::id::UserId::generate()),
    };
    app.registry
        .call(context, name, input)
        .await
        .expect("operation answers")
}

#[tokio::test]
async fn one_refused_value_saves_nothing_and_a_good_save_outlasts_a_restart() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path());
    let bad_indexer = json!({"kind": "tracker", "id": "broken", "item": {"pages_per_search": 2}});
    let answer = call(
        &app,
        "settings_save",
        json!({"values": {"pruning.keep_jobs": "5d", "schedules.ask_if_still_wanted_after": "soon"}, "config": [bad_indexer]}),
    )
    .await;
    let refused: Vec<(&str, &str)> = answer["errors"]
        .as_array()
        .expect("errors")
        .iter()
        .map(|e| {
            (
                e["kind"].as_str().unwrap_or(""),
                e["field"].as_str().unwrap_or(""),
            )
        })
        .collect();
    assert!(
        refused.contains(&("", "schedules.ask_if_still_wanted_after")),
        "{refused:?}"
    );
    assert!(
        refused.iter().any(|(kind, _)| *kind == "tracker"),
        "{refused:?}"
    );
    let view = call(&app, "settings_get", json!({})).await;
    assert_eq!(
        view["values"]["pruning"]["keep_jobs"], "90d",
        "nothing saved"
    );

    let (good_indexer, secrets) = form_tracker();
    let answer = call(
        &app,
        "settings_save",
        json!({"values": {"pruning.keep_jobs": "5d"}, "config": [good_indexer], "secrets": secrets}),
    )
    .await;
    assert_eq!(answer["errors"], json!([]), "{answer}");
    assert_eq!(answer["settings"], json!(["pruning.keep_jobs"]));
    assert_eq!(answer["restarting"], false, "no serve in this process");
    let events = call(&app, "event_list", json!({})).await;
    let names: Vec<&str> = events["items"]
        .as_array()
        .expect("items")
        .iter()
        .filter_map(|e| e["event"]["name"].as_str().or(e["name"].as_str()))
        .collect();
    assert!(names.contains(&"settings_saved"), "{events}");

    drop(app);
    let restarted = start(dir.path());
    let view = call(&restarted, "settings_get", json!({})).await;
    assert_eq!(view["values"]["pruning"]["keep_jobs"], "5d");
    assert_eq!(view["restarting"], false);

    let answer = call(
        &restarted,
        "settings_save",
        json!({"reset": ["pruning.keep_jobs"]}),
    )
    .await;
    assert_eq!(answer["errors"], json!([]), "{answer}");
    let view = call(&restarted, "settings_get", json!({})).await;
    assert_eq!(
        view["values"]["pruning"]["keep_jobs"], "90d",
        "back to its default"
    );
}

/// A settings file from before #3173, read as unset, would start Active. Each key a Config
/// file holds and no field names refuses too.
#[tokio::test]
async fn an_old_name_refuses_the_start_and_is_not_ignored() {
    let refused = |file: &str, text: &str| {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("state").join(file);
        std::fs::create_dir_all(path.parent().expect("a folder")).expect("folder");
        std::fs::write(&path, text).expect("written");
        match crate::try_app_in(dir.path(), crate::SourceConstants::default()) {
            Ok(_) => panic!("{text} started"),
            Err(error) => {
                let error = format!("{error:#}");
                let path = path.display().to_string();
                assert!(error.contains(&path), "{path} named in: {error}");
                error.replace(&path, "FILE")
            }
        }
    };
    assert_eq!(
        refused("settings.yaml", "serve:\n  mode: shadow\n"),
        "file FILE: unknown key `serve.mode`, did you mean `server.mode`?"
    );
    assert_eq!(
        refused("settings.yaml", "downloads:\n  give_up_after_minutes: 90\n"),
        "file FILE: unknown key `downloads.give_up_after_minutes`"
    );
    let tracker = "adapter: example-form\nurl: https://tracker.example/\nseeding:\n  \
                   managed: true\n  ration: 2\n";
    assert_eq!(
        refused("config/trackers/old.yaml", tracker),
        "file FILE: unknown key `seeding.ration`, did you mean `seeding.ratio`?"
    );
}

/// Reset on a key settings.yaml set once wrote null over it from a second file and turned
/// the download client off (#747): with one file a reset removes the key and leaves the rest.
#[tokio::test]
async fn a_reset_removes_its_key_from_settings_yaml_and_keeps_the_others() {
    let dir = tempfile::tempdir().expect("temp dir");
    let file = dir
        .path()
        .join("state")
        .join(bowerbird_settings::SETTINGS_FILE);
    std::fs::create_dir_all(dir.path().join("state")).expect("state folder");
    std::fs::write(
        &file,
        "qbittorrent:\n  url: http://127.0.0.1:1\n  save_path: /downloads\n",
    )
    .expect("settings.yaml written");
    let app = start(dir.path());
    let answer = call(
        &app,
        "settings_save",
        json!({"reset": ["qbittorrent.save_path"]}),
    )
    .await;
    assert_eq!(answer["errors"], json!([]), "{answer}");
    let text = std::fs::read_to_string(&file).expect("settings.yaml");
    assert!(text.contains("url: http://127.0.0.1:1"), "{text}");
    assert!(
        !text.contains("save_path") && !text.contains("null"),
        "{text}"
    );
    let names: Vec<_> = std::fs::read_dir(dir.path().join("state"))
        .expect("state folder")
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| name.ends_with(".yaml"))
        .collect();
    assert_eq!(
        names,
        [bowerbird_settings::SETTINGS_FILE],
        "one settings file"
    );

    drop(app);
    let restarted = start(dir.path());
    let view = call(&restarted, "settings_get", json!({})).await;
    assert_eq!(view["values"]["qbittorrent"]["url"], "http://127.0.0.1:1");
    assert_eq!(view["values"]["qbittorrent"]["save_path"], Value::Null);
    assert!(
        view["origins"]["qbittorrent.url"]
            .as_str()
            .is_some_and(|origin| origin.starts_with("file ")),
        "{view}"
    );
}

/// #491: a refused value names its key and what the Field takes, never a Rust type.
#[tokio::test]
async fn a_refused_value_says_what_its_field_takes() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path());
    let library = json!({"kind": "library", "id": "library", "item": {
        "media_paths": [{"id": "movies", "path": "/m", "storage": {"filesystem": "fat"}, "placement": [{"kind": "film"}]}],
        "ask_when_missing_more_than": "300",
    }});
    let answer = call(
        &app,
        "settings_save",
        json!({"values": {"schedules.ask_if_still_wanted_after": -5, "pruning.keep_jobs": "5", "storage.allow_unchecked_files": "yes"}, "config": [library]}),
    )
    .await;
    let refused: Vec<(&str, &str)> = answer["errors"]
        .as_array()
        .expect("errors")
        .iter()
        .map(|e| {
            (
                e["field"].as_str().unwrap_or(""),
                e["message"].as_str().unwrap_or(""),
            )
        })
        .collect();
    assert_eq!(
        refused,
        [
            ("pruning.keep_jobs", bowerbird_core::Span::EXPECTS),
            (
                "schedules.ask_if_still_wanted_after",
                bowerbird_core::Span::EXPECTS
            ),
            ("storage.allow_unchecked_files", "on or off"),
            (
                "media_paths.movies.storage.filesystem",
                "one of btrfs, xfs, zfs, plain"
            ),
            ("ask_when_missing_more_than", MAX_GONE_EXPECTS),
        ],
        "{answer}"
    );
}

/// What `ask_when_missing_more_than` takes, in the words both its typed check and a save give.
const MAX_GONE_EXPECTS: &str = "a percentage, at most 100%";

/// #2607: `ask_when_missing_more_than` over 100% is refused by its Field's bound, so the page's typed check
/// (`config_schema`'s `expects` and `maximum`) and a save say it in one text. 12.5% saves.
#[tokio::test]
async fn ask_when_missing_more_than_over_100_percent_is_refused_in_its_fields_words() {
    let dir = tempfile::tempdir().expect("temp dir");
    std::fs::create_dir_all(dir.path().join("m")).expect("media path");
    let app = start(dir.path());
    let schema = call(&app, "config_schema", json!({"kind": "library"})).await;
    let field = schema["fields"]["library"]
        .as_array()
        .expect("library fields")
        .iter()
        .find(|field| field["key"] == "ask_when_missing_more_than")
        .expect("ask_when_missing_more_than");
    assert_eq!(field["expects"], MAX_GONE_EXPECTS, "{field}");
    assert_eq!(field["maximum"], 100.0, "{field}");
    let save = |ask_when_missing_more_than: &str| {
        let item = json!({
            "media_paths": [{"id": "movies", "path": dir.path().join("m"), "placement": [{"kind": "film"}]}],
            "default_for_films": "movies",
            "default_for_shows": "movies",
            "ask_when_missing_more_than": ask_when_missing_more_than,
        });
        let config = json!([{"kind": "library", "id": "library", "item": item}]);
        call(
            &app,
            "settings_save",
            json!({"values": {}, "config": config}),
        )
    };
    let refused = save("150%").await;
    assert_eq!(
        refused["errors"],
        json!([{"field": "ask_when_missing_more_than", "id": "library", "kind": "library", "message": MAX_GONE_EXPECTS}]),
        "{refused}"
    );
    let saved = save("12.5%").await;
    assert_eq!(saved["errors"], json!([]), "{saved}");
}

/// #1473: Add Tracker sends an emptied field as null, or as "" once typed in and erased.
#[tokio::test]
async fn an_empty_tracker_field_is_refused_as_required() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path());
    for (item, field, message) in [
        (
            json!({"adapter": "example-form", "url": null}),
            "url",
            "required",
        ),
        (
            json!({"adapter": "example-form", "url": ""}),
            "url",
            "required",
        ),
        (
            json!({"adapter": "example-form", "url": "tracker.example"}),
            "url",
            "an address starting http:// or https://",
        ),
        (
            json!({"adapter": null, "url": "https://tracker.example/"}),
            "adapter",
            "required",
        ),
        (
            json!({"adapter": "example-form", "url": "https://tracker.example/", "username": ""}),
            "username",
            "required",
        ),
    ] {
        let tracker = json!({"kind": "tracker", "id": "added", "item": item});
        let answer = call(&app, "settings_save", json!({"config": [tracker]})).await;
        let refused: Vec<(&str, &str)> = answer["errors"]
            .as_array()
            .expect("errors")
            .iter()
            .map(|e| {
                (
                    e["field"].as_str().unwrap_or(""),
                    e["message"].as_str().unwrap_or(""),
                )
            })
            .collect();
        assert_eq!(refused, [(field, message)], "{item}: {answer}");
    }
}

/// An agent reorders Media paths with settings_save, and title_lookup's choice follows: the
/// first with a rule the Title matches.
#[tokio::test]
async fn moving_a_media_path_up_changes_where_a_title_goes() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (_relay, sources) = crate::relay_source::project_relay().await;
    let app = crate::app_with_sources(dir.path(), sources);
    let folder = |name: &str| {
        let path = dir.path().join(name);
        std::fs::create_dir_all(&path).expect("folder");
        path
    };
    let movies = json!({"id": "movies", "path": folder("movies"),
        "placement": [{"kind": "film", "tags": ["adventure"]}]});
    let scifi = json!({"id": "scifi", "path": folder("scifi"),
        "placement": [{"kind": "film", "tags": ["science-fiction"]}]});
    let save = |media_paths: Value| {
        json!({"config": [{"kind": "library", "id": "library", "item": {
            "media_paths": media_paths, "default_for_films": "movies", "default_for_shows": "movies",
        }}]})
    };
    let lookup = json!({"kind": "film", "tmdb_id": 438631});

    let saved = call(&app, "settings_save", save(json!([movies, scifi]))).await;
    assert_eq!(saved["errors"], json!([]), "{saved}");
    let looked = call(&app, "title_lookup", lookup.clone()).await;
    let choice = &looked["media_path_choice"];
    assert_eq!(
        (&choice["media_path_id"], &choice["rule"]),
        (
            &json!("movies"),
            &json!({"kind": "film", "tags": ["adventure"]})
        ),
        "{looked}"
    );
    assert_eq!(choice["matches"], json!(["movies", "scifi"]));

    let saved = call(&app, "settings_save", save(json!([scifi, movies]))).await;
    assert_eq!(saved["errors"], json!([]), "{saved}");
    let looked = call(&app, "title_lookup", lookup).await;
    let choice = &looked["media_path_choice"];
    assert_eq!(
        (&choice["media_path_id"], &choice["reason"]),
        (&json!("scifi"), &json!("rule")),
        "{looked}"
    );
    assert_eq!(
        choice["rule"],
        json!({"kind": "film", "tags": ["science-fiction"]})
    );
}

/// A Library stored with a Media path that takes every film above one with a rule, as builds
/// before saved it: it loads with that one as the default, so the rule below takes its films. The
/// next save writes it so.
#[tokio::test]
async fn a_stored_media_path_that_takes_everything_loads_as_the_default_below_the_rules() {
    let dir = tempfile::tempdir().expect("temp dir");
    let folder = |name: &str| {
        let path = dir.path().join(name);
        std::fs::create_dir_all(&path).expect("folder");
        path
    };
    let library = json!({
        "media_paths": [
            {"id": "movies", "path": folder("movies"), "placement": [{"kind": "film"}]},
            {"id": "scifi", "path": folder("scifi"),
                "placement": [{"kind": "film", "tags": ["science-fiction"]}]},
        ],
        "default_for_films": "movies", "default_for_shows": "movies",
    });
    // JSON is YAML.
    let file = dir.path().join("state/config/library/library.yaml");
    std::fs::create_dir_all(file.parent().expect("folder")).expect("config folder");
    std::fs::write(&file, library.to_string()).expect("library.yaml");
    let (_relay, sources) = crate::relay_source::project_relay().await;
    let app = crate::app_with_sources(dir.path(), sources);

    let listed = call(&app, "media_path_list", json!({})).await;
    let order: Vec<(&Value, &Value)> = listed["media_paths"]
        .as_array()
        .expect("media paths")
        .iter()
        .map(|m| (&m["media_path_id"], &m["default_for"]))
        .collect();
    assert_eq!(
        order,
        [
            (&json!("scifi"), &json!([])),
            (&json!("movies"), &json!(["film", "show"])),
        ],
        "{listed}"
    );
    let lookup = json!({"kind": "film", "tmdb_id": 438631});
    let looked = call(&app, "title_lookup", lookup).await;
    let choice = &looked["media_path_choice"];
    assert_eq!(
        (&choice["media_path_id"], &choice["reason"]),
        (&json!("scifi"), &json!("rule")),
        "{looked}"
    );

    let config = call(&app, "config_list", json!({"kind": "library"})).await;
    let mut item = config["kinds"][0]["items"][0]["item"].clone();
    item["add_files_found_on_disk"] = json!(false);
    let save = json!({"config": [{"kind": "library", "id": "library", "item": item}]});
    let saved = call(&app, "settings_save", save).await;
    assert_eq!(saved["errors"], json!([]), "{saved}");
    let written = std::fs::read_to_string(&file).expect("library.yaml");
    let at = |id: &str| written.find(&format!("id: {id}")).expect("listed");
    assert!(at("scifi") < at("movies"), "{written}");
    assert_eq!(written.matches("kind: film").count(), 1, "{written}");
}

/// `(field, message)` of each error a save answered.
fn refusals(answer: &Value) -> Vec<(String, String)> {
    answer["errors"]
        .as_array()
        .expect("errors")
        .iter()
        .map(|e| {
            let text = |key: &str| e[key].as_str().unwrap_or("").to_owned();
            (text("field"), text("message"))
        })
        .collect()
}

/// #2127: Media paths save only with a default for films and one for shows, each a listed
/// Media path. One Media path may be both.
#[tokio::test]
async fn media_paths_save_only_with_both_defaults() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path());
    let folder = |name: &str| {
        let path = dir.path().join(name);
        std::fs::create_dir_all(&path).expect("folder");
        path
    };
    let films = json!({"id": "films", "path": folder("films"), "placement": [{"kind": "film"}]});
    let shows = json!({"id": "shows", "path": folder("shows"), "placement": [{"kind": "show"}]});
    let save =
        |item: Value| json!({"config": [{"kind": "library", "id": "library", "item": item}]});

    let answer = call(
        &app,
        "settings_save",
        save(json!({"media_paths": [films, shows], "default_for_films": "films"})),
    )
    .await;
    assert_eq!(
        refusals(&answer),
        [(
            "default_for_shows".to_owned(),
            "pick the default for shows".to_owned()
        )],
        "{answer}"
    );

    let both = json!({"media_paths": [films, shows], "default_for_films": "shows", "default_for_shows": "shows"});
    let answer = call(&app, "settings_save", save(both)).await;
    assert_eq!(answer["errors"], json!([]), "{answer}");

    let saved = json!({"media_paths": [films, shows], "default_for_films": "films", "default_for_shows": "shows"});
    let answer = call(&app, "settings_save", save(saved)).await;
    assert_eq!(answer["errors"], json!([]), "{answer}");
    let listed = call(&app, "media_path_list", json!({})).await;
    let default_for: Vec<&Value> = listed["media_paths"]
        .as_array()
        .expect("media paths")
        .iter()
        .map(|m| &m["default_for"])
        .collect();
    assert_eq!(
        default_for,
        [&json!(["film"]), &json!(["show"])],
        "{listed}"
    );
    let info = call(&app, "system_info", json!({})).await;
    assert!(
        !info["hard_errors"]
            .as_array()
            .expect("hard errors")
            .iter()
            .any(|e| e["kind"] == "media_path_defaults"),
        "{info}"
    );
    let without =
        json!({"media_paths": [shows], "default_for_films": "films", "default_for_shows": "shows"});
    let answer = call(&app, "settings_save", save(without)).await;
    assert_eq!(
        refusals(&answer),
        [(
            "default_for_films".to_owned(),
            "cannot remove `films`: it is the default for films".to_owned()
        )],
        "{answer}"
    );
    let listed = call(&app, "config_list", json!({"kind": "library"})).await;
    assert_eq!(
        listed["kinds"][0]["items"][0]["item"]["media_paths"]
            .as_array()
            .map(Vec::len),
        Some(2),
        "nothing saved: {listed}"
    );
}

/// #2222: `media_path_list` says why a Media path cannot be removed in the words the save
/// refuses its removal with, so Remove says it before asking. #2518: a default can go in a save
/// that names the new default, so its removal is refused only by a save that does not.
#[tokio::test]
async fn a_media_path_says_what_a_save_removing_it_refuses() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path());
    let folder = |name: &str| {
        let path = dir.path().join(name);
        std::fs::create_dir_all(&path).expect("folder");
        path
    };
    let entry = |id: &str| json!({"id": id, "path": folder(id), "placement": [{"kind": "film"}]});
    let library = |ids: &[&str], films: &str, shows: &str| {
        let media_paths: Vec<Value> = ids.iter().map(|id| entry(id)).collect();
        json!({"config": [{"kind": "library", "id": "library", "item": {
            "media_paths": media_paths, "default_for_films": films, "default_for_shows": shows,
        }}]})
    };
    let remove_refused = |listed: &Value, id: &str| -> Value {
        listed["media_paths"]
            .as_array()
            .expect("media paths")
            .iter()
            .find(|m| m["media_path_id"] == id)
            .map_or(Value::Null, |m| m["remove_refused"].clone())
    };

    let answer = call(
        &app,
        "settings_save",
        library(&["films", "shows", "extra"], "films", "shows"),
    )
    .await;
    assert_eq!(answer["errors"], json!([]), "{answer}");
    let listed = call(&app, "media_path_list", json!({})).await;
    for id in ["films", "shows", "extra"] {
        assert_eq!(remove_refused(&listed, id), json!([]), "{id}: {listed}");
    }
    let answer = call(
        &app,
        "settings_save",
        library(&["shows", "extra"], "films", "shows"),
    )
    .await;
    let messages: Vec<String> = refusals(&answer).into_iter().map(|(_, m)| m).collect();
    assert_eq!(
        json!(messages),
        json!(["cannot remove `films`: it is the default for films"]),
        "{answer}"
    );
    let answer = call(
        &app,
        "settings_save",
        library(&["shows", "extra"], "extra", "shows"),
    )
    .await;
    assert_eq!(answer["errors"], json!([]), "{answer}");

    let answer = call(&app, "settings_save", library(&["films"], "films", "films")).await;
    assert_eq!(answer["errors"], json!([]), "{answer}");
    let listed = call(&app, "media_path_list", json!({})).await;
    let said = json!(["at least one Media path"]);
    assert_eq!(remove_refused(&listed, "films"), said.clone(), "{listed}");
    let answer = call(&app, "settings_save", library(&[], "films", "films")).await;
    let messages: Vec<String> = refusals(&answer).into_iter().map(|(_, m)| m).collect();
    assert_eq!(json!(messages), said, "{answer}");
}

/// #2335: an overlap the disk made after the save refuses removing a third Media path, as the
/// save does.
#[tokio::test]
async fn a_media_path_remove_says_every_refusal_of_the_librarys_save() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path());
    let folder = |name: &str| {
        let path = dir.path().join(name);
        std::fs::create_dir_all(&path).expect("folder");
        path
    };
    let entry = |id: &str| json!({"id": id, "path": folder(id), "placement": [{"kind": "film"}]});
    let library = |ids: &[&str]| {
        let media_paths: Vec<Value> = ids.iter().map(|id| entry(id)).collect();
        json!({"config": [{"kind": "library", "id": "library", "item": {
            "media_paths": media_paths, "default_for_films": "films", "default_for_shows": "films",
        }}]})
    };
    let answer = call(&app, "settings_save", library(&["films", "shows", "extra"])).await;
    assert_eq!(answer["errors"], json!([]), "{answer}");

    let shows = dir.path().join("shows");
    bowerbird_core::confined::remove_dir_all(dir.path(), &shows).expect("shows folder");
    std::os::unix::fs::symlink(folder("films/inside"), &shows).expect("link");
    let listed = call(&app, "media_path_list", json!({})).await;
    let extra = (listed["media_paths"]
        .as_array()
        .expect("media paths")
        .iter())
    .find(|m| m["media_path_id"] == "extra")
    .map_or(Value::Null, |m| m["remove_refused"].clone());
    // #2485: each half says what its own path takes, so Remove names whose path it is.
    let halves = json!([
        "`media_paths.films.path` A folder that does not hold Media path shows",
        "`media_paths.shows.path` A folder outside Media path films",
    ]);
    assert_eq!(extra, halves, "{listed}");

    let answer = call(&app, "settings_save", library(&["films", "shows"])).await;
    let messages: Vec<String> = (refusals(&answer).into_iter())
        .map(|(field, message)| format!("`{field}` {message}"))
        .collect();
    assert_eq!(json!(messages), extra, "{answer}");
}

/// #2127: a `library.yaml` written before the defaults loads, and the Hard error names both.
/// `no_media_path.rs` shows it places as before.
#[tokio::test]
async fn a_library_without_defaults_loads_with_a_hard_error_naming_them() {
    let dir = tempfile::tempdir().expect("temp dir");
    let films = dir.path().join("films");
    std::fs::create_dir_all(&films).expect("folder");
    let config = dir.path().join("state/config/library");
    std::fs::create_dir_all(&config).expect("config folder");
    let yaml = format!(
        "media_paths:\n  - id: films\n    path: {}\n    placement: [{{kind: film}}]\n",
        films.display()
    );
    std::fs::write(config.join("library.yaml"), yaml).expect("library.yaml");
    let app = start(dir.path());

    let info = call(&app, "system_info", json!({})).await;
    let defaults: Vec<&Value> = info["hard_errors"]
        .as_array()
        .expect("hard errors")
        .iter()
        .filter(|e| e["kind"] == "media_path_defaults")
        .collect();
    assert_eq!(
        defaults,
        [
            &json!({"kind": "media_path_defaults", "warning_ids": [], "dismissed": false, "missing": ["film", "show"]})
        ],
        "{info}"
    );
    let listed = call(&app, "media_path_list", json!({})).await;
    assert_eq!(
        listed["media_paths"][0]["default_for"],
        json!([]),
        "{listed}"
    );
}

/// Operations and errors address a Media path by its id, so two with one id are refused.
#[tokio::test]
async fn two_media_paths_with_one_id_are_refused_by_it() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path());
    let library = json!({"kind": "library", "id": "library", "item": {
        "media_paths": [{"id": "movies", "path": "/m"}, {"id": "movies", "path": "/n"}],
    }});
    let answer = call(&app, "settings_save", json!({ "config": [library] })).await;
    let refused = &answer["errors"];
    assert_eq!(
        refused,
        &json!([{"kind": "library", "id": "library", "field": "media_paths.movies", "message": "taken"}]),
        "{answer}"
    );
    let listed = call(&app, "config_list", json!({"kind": "library"})).await;
    assert_eq!(listed["kinds"][0]["items"], json!([]), "{listed}");
}

/// A save that changes a restart key restarts `serve`; the start that follows runs with
/// every saved value.
#[tokio::test]
async fn a_saved_setting_restarts_serve_and_is_in_force_after() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path());
    let serve = app.saved.restart();
    let (indexer, secrets) = form_tracker();
    let answer = call(
        &app,
        "settings_save",
        json!({"config": [indexer], "secrets": secrets}),
    )
    .await;
    assert_eq!(answer["restarting"], false, "Config applies without one");
    assert!(serve.borrow().is_none());

    let values = json!({
        "server.mode": "shadow",
    });
    let answer = call(&app, "settings_save", json!({ "values": values })).await;
    assert_eq!(answer["errors"], json!([]), "{answer}");
    assert_eq!(answer["restarting"], true);
    assert!(serve.borrow().is_some(), "serve's signal to restart");
    let view = call(&app, "settings_get", json!({})).await;
    assert_eq!(view["restarting"], true);

    drop((serve, app));
    let restarted = start(dir.path());
    let view = call(&restarted, "settings_get", json!({})).await;
    assert_eq!(view["values"]["server"]["mode"], "shadow");
}

/// #2681: OIDC builds its Redirect URL from `server.public_url`, so it is refused without one:
/// by a save turning it on, by a save removing the URL under it, and by a settings file.
#[tokio::test]
async fn oidc_needs_a_public_url_by_every_way_it_is_set() {
    let oidc = json!({
        "issuer": "https://id.example.com",
        "client_id": "bowerbird",
        "client_secret": "auth.oidc.client_secret",
        "allowed_domains": ["example.com"],
    });
    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path());
    let serve = app.saved.restart();
    let alone = json!({"values": {"auth.oidc": oidc}, "secrets": {"auth.oidc.client_secret": "x"}});
    let answer = call(&app, "settings_save", alone).await;
    assert_eq!(
        refusals(&answer).first().map(|(field, _)| field.as_str()),
        Some("auth.oidc.enabled"),
        "{answer}"
    );
    assert!(
        answer["errors"][0]["message"]
            .as_str()
            .unwrap_or_default()
            .contains("server.public_url"),
        "{answer}"
    );
    let view = call(&app, "settings_get", json!({})).await;
    assert!(
        view["values"]["auth"]["oidc"].is_null(),
        "nothing saved: {view}"
    );

    let both = json!({
        "values": {"auth.oidc": oidc, "server.public_url": "https://bowerbird.example.com"},
        "secrets": {"auth.oidc.client_secret": "x"},
    });
    let answer = call(&app, "settings_save", both).await;
    assert_eq!(answer["errors"], json!([]), "{answer}");
    assert_eq!(answer["restarting"], true);
    drop(serve);

    let answer = call(
        &app,
        "settings_save",
        json!({"reset": ["server.public_url"]}),
    )
    .await;
    assert_eq!(
        refusals(&answer).first().map(|(field, _)| field.as_str()),
        Some("auth.oidc.enabled"),
        "{answer}"
    );
    drop(app);

    let dir = tempfile::tempdir().expect("temp dir");
    let state = dir.path().join("state");
    std::fs::create_dir_all(&state).expect("state folder");
    std::fs::write(
        state.join(bowerbird_settings::SETTINGS_FILE),
        "auth:\n  oidc:\n    issuer: 'https://id.example.com'\n    client_id: c\n    client_secret: auth.oidc.client_secret\n",
    )
    .expect("settings.yaml");
    let error = match crate::try_app_in(dir.path(), crate::SourceConstants::default()) {
        Ok(_) => panic!("started with oidc and no public_url"),
        Err(error) => format!("{error:#}"),
    };
    assert!(error.contains("server.public_url"), "{error}");
}

const DNS_NAME: &str = "https://bowerbird.example.com";

/// Bowerbird started on `text` as its settings file.
fn started_on(dir: &Path, text: &str) -> anyhow::Result<crate::App> {
    let state = dir.join("state");
    std::fs::create_dir_all(&state).expect("state folder");
    std::fs::write(state.join(bowerbird_settings::SETTINGS_FILE), text).expect("settings.yaml");
    crate::try_app_in(dir, crate::SourceConstants::default())
}

/// A settings file with the DNS name if `named`, then `on`: what needs it.
fn needs_name_file(named: bool, on: &str) -> String {
    let (lets_encrypt, oidc) = match on.strip_prefix(LETS_ENCRYPT_ON) {
        Some(oidc) => (LETS_ENCRYPT_ON, oidc),
        None => ("", on),
    };
    let name = if named {
        format!("  public_url: '{DNS_NAME}'\n")
    } else {
        String::new()
    };
    format!("server:\n{name}{lets_encrypt}  metrics: true\nauth:\n  token_lifetime: 90d\n{oidc}")
}

const OIDC_ON: &str = "  oidc:\n    issuer: 'https://id.example.com'\n    client_id: c\n    client_secret: auth.oidc.client_secret\n";
const LETS_ENCRYPT_ON: &str = "  lets_encrypt_email: you@example.com\n";

/// The refusal at `server.public_url`, whether it is reset or saved empty; nothing is saved.
async fn clearing_refused(on: &str) -> String {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = started_on(dir.path(), &needs_name_file(true, on)).expect("starts");
    let mut said = Vec::new();
    for clear in [
        json!({"reset": ["server.public_url"]}),
        json!({"values": {"server.public_url": null}}),
    ] {
        let answer = call(&app, "settings_save", clear).await;
        let at_name =
            (refusals(&answer).into_iter()).find(|(field, _)| field == "server.public_url");
        said.push(at_name.unwrap_or_else(|| panic!("{answer}")).1);
        let view = call(&app, "settings_get", json!({})).await;
        assert_eq!(view["values"]["server"]["public_url"], DNS_NAME);
    }
    assert_eq!(said[0], said[1]);
    said.remove(0)
}

fn start_refused(on: &str) -> String {
    let dir = tempfile::tempdir().expect("temp dir");
    match started_on(dir.path(), &needs_name_file(false, on)) {
        Ok(_) => panic!("started without a DNS name: {on}"),
        Err(error) => format!("{error:#}"),
    }
}

#[tokio::test]
async fn the_dns_name_cannot_be_cleared_while_oidc_is_on() {
    let said = clearing_refused(OIDC_ON).await;
    assert_eq!(said, "cannot be empty while auth.oidc is on");
}

#[tokio::test]
async fn the_dns_name_cannot_be_cleared_while_lets_encrypt_is_on() {
    let said = clearing_refused(LETS_ENCRYPT_ON).await;
    assert_eq!(
        said,
        "cannot be empty while server.lets_encrypt_email is on"
    );
    let said = clearing_refused(&format!("{LETS_ENCRYPT_ON}{OIDC_ON}")).await;
    // Let's Encrypt says it first; turned off, OIDC does.
    assert_eq!(
        said,
        "cannot be empty while server.lets_encrypt_email is on"
    );
}

#[tokio::test]
async fn oidc_cannot_be_turned_on_without_the_dns_name() {
    let dir = tempfile::tempdir().expect("temp dir");
    let off = format!("{OIDC_ON}    enabled: false\n");
    let app = started_on(dir.path(), &needs_name_file(true, &off)).expect("starts");
    // Off, it needs no DNS name.
    let answer = call(
        &app,
        "settings_save",
        json!({"reset": ["server.public_url"]}),
    )
    .await;
    assert_eq!(answer["errors"], json!([]), "{answer}");
    drop(app);

    let dir = tempfile::tempdir().expect("temp dir");
    let app = started_on(dir.path(), &needs_name_file(false, &off)).expect("starts");
    let turn_on = json!({"values": {"auth.oidc.enabled": true}});
    let answer = call(&app, "settings_save", turn_on).await;
    assert!(
        (refusals(&answer).iter()).any(|(field, _)| field == "auth.oidc.enabled"),
        "{answer}"
    );
    assert!(start_refused(OIDC_ON).contains("server.public_url"));
}

#[tokio::test]
async fn lets_encrypt_cannot_be_turned_on_without_the_dns_name() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path());
    let turn_on = json!({"values": {"server.lets_encrypt_email": "you@example.com"}});
    let answer = call(&app, "settings_save", turn_on).await;
    let refused = refusals(&answer);
    assert_eq!(refused.len(), 1, "{answer}");
    assert_eq!(refused[0].0, "server.public_url");
    assert!(
        refused[0].1.contains("server.lets_encrypt_email"),
        "{answer}"
    );
    let view = call(&app, "settings_get", json!({})).await;
    assert!(
        view["values"]["server"]["lets_encrypt_email"].is_null(),
        "{view}"
    );
    assert!(start_refused(LETS_ENCRYPT_ON).contains("server.public_url"));
}

/// Config written by hand, as a save refuses one naming an unset Secret.
fn hand_written(dir: &Path, folder: &str, id: &str, text: &str) {
    let folder = dir.join("state/config").join(folder);
    std::fs::create_dir_all(&folder).expect("config folder");
    std::fs::write(folder.join(format!("{id}.yaml")), text).expect("config file");
}

/// A Secret's value typed where its name goes, which a TMDB v3 key fits, is refused in a
/// Config item and in settings alike, and the answer does not carry it.
#[tokio::test]
async fn a_secret_value_typed_as_its_name_is_refused_unechoed() {
    const VALUE: &str = "0123456789abcdef0123456789abcdef";
    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path());
    let indexer = json!({"kind": "tracker", "id": "one", "item": {
        "adapter": "example-key", "variables": {"key_header": "X-Api-Key"},
        "url": "http://127.0.0.1:1/", "api_key": VALUE,
    }});
    let typed = json!({"config": [indexer], "values": {"tmdb.api_key": VALUE}});
    let answer = call(&app, "settings_save", typed).await;
    let fields: Vec<&str> = (answer["errors"].as_array().expect("errors").iter())
        .filter_map(|error| error["field"].as_str())
        .collect();
    assert_eq!(fields, ["tmdb.api_key", "api_key"], "{answer}");
    assert!(!answer.to_string().contains(VALUE), "echoed: {answer}");
    let listed = call(&app, "config_list", json!({"kind": "tracker"})).await;
    assert_eq!(listed["kinds"][0]["items"], json!([]), "{listed}");
}

/// An Indexer naming a Secret not yet set is ignored; the Secret set in a later save is in
/// force at once, and no answer carries its value.
#[tokio::test]
async fn a_secret_saved_later_is_in_force_at_once_and_never_echoed() {
    const VALUE: &str = "dummy-k3y-536";
    let dir = tempfile::tempdir().expect("temp dir");
    hand_written(
        dir.path(),
        "trackers",
        "one",
        "adapter: example-key\nvariables: {key_header: X-Api-Key}\nurl: http://127.0.0.1:1/\napi_key: tracker.one.api_key\n",
    );
    let app = start(dir.path());
    let listed = call(&app, "config_list", json!({"kind": "tracker"})).await;
    let errors = &listed["kinds"][0]["items"][0]["errors"];
    assert!(errors.to_string().contains("is not set"), "{listed}");

    let secrets = json!({"tracker.one.api_key": VALUE});
    let answer = call(&app, "settings_save", json!({ "secrets": secrets })).await;
    assert_eq!(answer["errors"], json!([]), "{answer}");
    let listed = call(&app, "config_list", json!({"kind": "tracker"})).await;
    assert_eq!(
        listed["kinds"][0]["items"][0]["errors"],
        json!([]),
        "{listed}"
    );
    let secrets = call(&app, "secret_list", json!({})).await;
    for text in [answer.to_string(), listed.to_string(), secrets.to_string()] {
        assert!(!text.contains(VALUE), "echoed: {text}");
    }
    let used_by = &secrets["secrets"][1]["used_by"][0];
    assert_eq!(used_by["id"], "one", "{secrets}");
}

/// #552: an Indexer without its Secret is not in `tracker_list` (Settings reads it off);
/// once the Secret is saved it is, with no session, refusal or pause (ready).
#[tokio::test]
async fn an_indexer_without_its_secret_is_off_and_with_it_ready() {
    let dir = tempfile::tempdir().expect("temp dir");
    hand_written(
        dir.path(),
        "trackers",
        "ok",
        "adapter: example-form\nurl: http://127.0.0.1:1/\nusername: tracker.ok.username\npassword: tracker.ok.password\n",
    );
    let app = start(dir.path());
    let (_, secrets) = form_tracker();
    let listed = call(&app, "tracker_list", json!({})).await;
    assert_eq!(listed["trackers"], json!([]), "{listed}");

    let answer = call(&app, "settings_save", json!({ "secrets": secrets })).await;
    assert_eq!(answer["errors"], json!([]), "{answer}");
    let listed = call(&app, "tracker_list", json!({})).await;
    let ok = &listed["trackers"][0];
    assert_eq!(ok["id"], "ok", "{listed}");
    assert_eq!(ok["standing"], "none", "{listed}");
    assert!(
        ok.get("sign_in_hold").is_none() && ok.get("refused_until").is_none(),
        "{listed}"
    );
}

/// #2662: the signing key, read at start, shows its last use by `session`; a Secret only
/// listed, or read for a Tracker's state, shows none.
#[tokio::test]
async fn secret_list_shows_a_last_use_and_a_listing_keeps_none() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path());
    let (indexer, secrets) = form_tracker();
    let input = json!({"config": [indexer], "secrets": secrets});
    let answer = call(&app, "settings_save", input).await;
    assert_eq!(answer["errors"], json!([]), "{answer}");
    call(&app, "tracker_list", json!({})).await;
    call(&app, "secret_list", json!({})).await;

    let listed = call(&app, "secret_list", json!({})).await;
    let last_uses: Vec<(&str, Option<&Value>)> = listed["secrets"]
        .as_array()
        .expect("secrets")
        .iter()
        .map(|secret| {
            (
                secret["name"].as_str().unwrap_or(""),
                secret.get("last_use"),
            )
        })
        .collect();
    let [(key, Some(used)), (_, None), (_, None)] = last_uses.as_slice() else {
        panic!("{listed}");
    };
    assert_eq!(*key, "auth.session_signing_key");
    assert_eq!(used["by"], "session", "{listed}");
    let at = used["at"].as_str().unwrap_or("");
    assert!(bowerbird_core::date::seconds(at).is_some(), "{listed}");
}

/// #604: `secret_remove` refuses a Secret anything names, naming what; Bowerbird's own
/// without a hint, and `settings_save` refuses to set that one (#751). One nothing names is
/// removed.
#[tokio::test]
async fn a_secret_in_use_is_refused_and_an_unused_one_removed() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path());
    let (indexer, secrets) = form_tracker();
    let spare = json!({"spare": "x"});
    for input in [
        json!({"config": [indexer], "secrets": secrets}),
        json!({"secrets": spare}),
    ] {
        let answer = call(&app, "settings_save", input).await;
        assert_eq!(answer["errors"], json!([]), "{answer}");
    }
    let refused = async |name: &str| {
        let context = CallContext {
            caller: Caller::User(bowerbird_core::id::UserId::generate()),
        };
        let input = json!({ "name": name });
        match app.registry.call(context, "secret_remove", input).await {
            Ok(answer) => panic!("{name} removed: {answer}"),
            Err(error) => (error.kind, error.message, error.hint),
        }
    };

    let (kind, message, hint) = refused("auth.session_signing_key").await;
    assert_eq!(kind, bowerbird_core::ErrorKind::Conflict);
    assert_eq!(
        message,
        "Secret auth.session_signing_key is used by session"
    );
    assert_eq!(hint, None);
    let answer = call(
        &app,
        "settings_save",
        json!({"secrets": {"auth.session_signing_key": "x"}}),
    )
    .await;
    assert_eq!(
        answer["errors"],
        json!([{"kind": null, "id": null, "field": "auth.session_signing_key", "message": "auth.session_signing_key is Bowerbird's own Secret: it is never set"}]),
        "{answer}"
    );
    let (kind, message, hint) = refused("tracker.ok.password").await;
    assert_eq!(kind, bowerbird_core::ErrorKind::Conflict);
    assert_eq!(
        message,
        "Secret tracker.ok.password is used by tracker ok password"
    );
    assert_eq!(
        hint.as_deref(),
        Some("name another Secret there, or remove the field, first")
    );

    call(&app, "secret_remove", json!({"name": "spare"})).await;
    let listed = call(&app, "secret_list", json!({})).await;
    let names: Vec<&str> = listed["secrets"]
        .as_array()
        .expect("secrets")
        .iter()
        .filter_map(|secret| secret["name"].as_str())
        .collect();
    assert_eq!(
        names,
        [
            "auth.session_signing_key",
            "tracker.ok.password",
            "tracker.ok.username",
        ]
    );
}

/// #746: an agent changes a setting, a Config item and a Secret through settings_save
/// alone, reads each back, and is told by name of a key no field names.
#[tokio::test]
async fn settings_save_is_the_one_write_for_settings_config_and_secrets() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path());
    let mut writes: Vec<&str> = app
        .registry
        .iter()
        .filter(|spec| !spec.read_only)
        .map(|spec| spec.name)
        .filter(|name| {
            ["settings_", "config_", "secret_"]
                .iter()
                .any(|area| name.starts_with(area))
        })
        .collect();
    writes.sort_unstable();
    assert_eq!(writes, ["secret_remove", "settings_save"]);

    let values = json!({"values": {"schedules.ask_if_still_wanted_after": "9d"}});
    let answer = call(&app, "settings_save", values).await;
    assert_eq!(answer["errors"], json!([]), "{answer}");
    let view = call(&app, "settings_get", json!({})).await;
    assert_eq!(
        view["values"]["schedules"]["ask_if_still_wanted_after"],
        "9d"
    );

    let profile =
        |item: Value| json!({"config": [{"kind": "profile", "id": "mine", "item": item}]});
    let levels = json!({"levels": [{"resolution": "1080p"}]});
    let answer = call(&app, "settings_save", profile(levels)).await;
    assert_eq!(answer["config"][0]["action"], "create", "{answer}");
    let listed = call(&app, "config_list", json!({"kind": "profile"})).await;
    let items = listed["kinds"][0]["items"].as_array().expect("items");
    assert!(items.iter().any(|item| item["id"] == "mine"), "{listed}");
    let answer = call(&app, "settings_save", profile(Value::Null)).await;
    assert_eq!(answer["config"][0]["action"], "delete", "{answer}");

    let secrets = json!({"secrets": {"spare": "x"}});
    let answer = call(&app, "settings_save", secrets).await;
    assert_eq!(answer["errors"], json!([]), "{answer}");
    let listed = call(&app, "secret_list", json!({})).await;
    let spare = listed["secrets"]
        .as_array()
        .and_then(|secrets| secrets.iter().find(|secret| secret["name"] == "spare"));
    assert_eq!(
        spare.map(|spare| &spare["set"]),
        Some(&json!(true)),
        "{listed}"
    );

    let typos = json!({
        "values": {"wants.typo": 1},
        "config": [{"kind": "profile", "id": "mine", "item": {"levels": [{"resolution": "1080p", "old_size": 4}]}}],
    });
    let answer = call(&app, "settings_save", typos).await;
    let refused: Vec<&str> = answer["errors"]
        .as_array()
        .expect("errors")
        .iter()
        .filter_map(|error| error["field"].as_str())
        .collect();
    assert_eq!(refused, ["wants.typo", "levels.0.old_size"], "{answer}");
}

async fn event_count(app: &crate::App) -> usize {
    let events = call(app, "event_list", json!({})).await;
    events["items"].as_array().map_or(0, Vec::len)
}

/// #865: a save that changes nothing, as an agent unsure the first went through repeats it,
/// answers empty lists and logs nothing.
#[tokio::test]
async fn a_repeated_save_changes_nothing_and_logs_nothing() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path());
    let save = json!({
        "values": {"pruning.keep_jobs": "5d"},
        "config": [{"kind": "profile", "id": "mine", "item": {"levels": [{"resolution": "1080p"}]}}],
        "secrets": {"spare": "x"},
    });
    let first = call(&app, "settings_save", save.clone()).await;
    assert_eq!(first["settings"], json!(["pruning.keep_jobs"]), "{first}");
    assert_eq!(first["secrets"], json!(["spare"]), "{first}");
    assert_eq!(first["config"][0]["action"], "create", "{first}");
    let logged = event_count(&app).await;

    let again = call(&app, "settings_save", save).await;
    assert_eq!(again["errors"], json!([]), "{again}");
    assert_eq!(again["settings"], json!([]), "{again}");
    assert_eq!(again["secrets"], json!([]), "{again}");
    assert_eq!(again["config"], json!([]), "{again}");
    assert_eq!(event_count(&app).await, logged, "no Event");

    let unset = json!({"reset": ["schedules.ask_if_still_wanted_after"]});
    let reset = call(&app, "settings_save", unset).await;
    assert_eq!(
        reset["settings"],
        json!([]),
        "a key at its default: {reset}"
    );
    assert_eq!(event_count(&app).await, logged, "no Event");
}

/// #818: a save refuses a Media path whose folder is missing or unreadable, by its `path`;
/// a read-only one saves. One already saved that went missing does not block an edit.
#[tokio::test]
async fn a_media_path_folder_missing_or_unreadable_is_refused_and_a_read_only_one_saved() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path());
    let media = tempfile::tempdir().expect("media dir");
    let folder = |name: &str, mode: u32| {
        let path = media.path().join(name);
        std::fs::create_dir(&path).expect("folder");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).expect("mode");
        path
    };
    let films = folder("films", 0o755);
    let locked = folder("locked", 0o000);
    let read_only = folder("read-only", 0o555);
    let gone = media.path().join("gone");
    let file = media.path().join("file");
    std::fs::write(&file, "").expect("file");
    let library = |media_paths: Value| {
        json!({"config": [{"kind": "library", "id": "library", "item": {
            "media_paths": media_paths,
            "default_for_films": media_paths[0]["id"], "default_for_shows": media_paths[0]["id"],
        }}]})
    };
    let refused = |answer: &Value| -> Vec<(String, String)> {
        answer["errors"]
            .as_array()
            .expect("errors")
            .iter()
            .map(|e| {
                let text = |key: &str| e[key].as_str().unwrap_or("").to_owned();
                (text("field"), text("message"))
            })
            .collect()
    };
    let pair = |field: &str, message: &str| (field.to_owned(), message.to_owned());

    let answer = call(
        &app,
        "settings_save",
        library(json!([
            {"id": "films", "path": films}, {"id": "gone", "path": gone},
            {"id": "locked", "path": locked}, {"id": "file", "path": file},
        ])),
    )
    .await;
    // Root reads any folder, as on a runner in a container.
    let can_lock = std::fs::read_dir(&locked).is_err();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).expect("unlock");
    let mut expected = vec![pair("media_paths.gone.path", "no such folder")];
    if can_lock {
        expected.push(pair("media_paths.locked.path", "cannot be read"));
    }
    expected.push(pair("media_paths.file.path", "not a folder"));
    assert_eq!(refused(&answer), expected, "{answer}");

    let answer = call(
        &app,
        "settings_save",
        library(json!([{"id": "films", "path": films}, {"id": "kept", "path": read_only}])),
    )
    .await;
    assert_eq!(refused(&answer), [], "{answer}");

    bowerbird_core::confined::remove_dir_all(media.path(), &read_only).expect("unmounted");
    let answer = call(
        &app,
        "settings_save",
        library(json!([
            {"id": "films", "path": films, "placement": [{"kind": "film"}]},
            {"id": "kept", "path": read_only},
        ])),
    )
    .await;
    assert_eq!(
        refused(&answer),
        [],
        "an unchanged path is not checked: {answer}"
    );
}

/// #1861: a save is judged on the Library it leaves. The only Media path gives way to two
/// inside its folder in one save; two that nest are refused at both, and only for that.
#[tokio::test]
async fn the_only_media_path_is_replaced_by_two_inside_it_in_one_save() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path());
    let media = tempfile::tempdir().expect("media dir");
    let films = media.path().join("films");
    let shows = media.path().join("shows");
    std::fs::create_dir(&films).expect("films");
    std::fs::create_dir(&shows).expect("shows");
    let save = |media_paths: Value| {
        let app = &app;
        async move {
            let answer = call(
                app,
                "settings_save",
                json!({"config": [{"kind": "library", "id": "library", "item": {
                    "media_paths": media_paths,
                    "default_for_films": media_paths[0]["id"], "default_for_shows": media_paths[0]["id"],
                }}]}),
            )
            .await;
            let fields: Vec<String> = answer["errors"]
                .as_array()
                .expect("errors")
                .iter()
                .map(|e| e["field"].as_str().unwrap_or("").to_owned())
                .collect();
            (answer, fields)
        }
    };

    let (answer, fields) = save(json!([{"id": "library", "path": media.path()}])).await;
    assert_eq!(fields, Vec::<String>::new(), "{answer}");
    let (answer, fields) = save(json!([
        {"id": "films", "path": films}, {"id": "shows", "path": shows},
    ]))
    .await;
    assert_eq!(fields, Vec::<String>::new(), "{answer}");

    let (answer, fields) = save(json!([
        {"id": "library", "path": media.path()}, {"id": "films", "path": films},
    ]))
    .await;
    assert_eq!(
        fields,
        ["media_paths.films.path", "media_paths.library.path"],
        "{answer}"
    );
}

/// A made-up Adapter: no site is called.
fn adapter(name: &str) -> Value {
    let source = "fn feed_request(feed) { #{ url: url(feed.url, \"rss\") } }\n\
        fn search_request(query) { #{ url: url(query.url, \"search\", #{ q: query.name }) } }\n\
        fn parse(response) { #{ listings: [] } }\n";
    json!({"name": name, "url": "https://tracker.example/", "search": ["film"], "source": source})
}

/// #1163: an Adapter and the Indexer using it save in one call, in either order, and the Indexer
/// is checked against that Adapter. A refused Adapter refuses both, naming only its own fault.
#[tokio::test]
async fn an_adapter_and_its_tracker_save_in_one_call() {
    let plain = adapter("Example");
    let mut needs_key = plain.clone();
    needs_key["variables"] = json!([{"name": "api_key", "label": "API Key", "secret": true}]);
    let adapter = |item: &Value| json!({"kind": "adapter", "id": "example", "item": item});
    let indexer = json!({"kind": "tracker", "id": "example", "item": {
        "adapter": "example", "url": "http://127.0.0.1:1/",
    }});
    // No Secrets: setting one reloads every kind, which would hide the order they load in.
    let saved = async |changes: Value| {
        let dir = tempfile::tempdir().expect("temp dir");
        let app = start(dir.path());
        let answer = call(&app, "settings_save", json!({"config": changes})).await;
        let listed = call(&app, "tracker_list", json!({})).await;
        (answer, listed["trackers"].clone())
    };

    for changes in [
        json!([adapter(&plain), indexer]),
        json!([indexer, adapter(&plain)]),
    ] {
        let (answer, indexers) = saved(changes).await;
        assert_eq!(answer["errors"], json!([]), "{answer}");
        assert_eq!(indexers[0]["id"], "example", "{indexers}");
    }

    let (answer, _) = saved(json!([indexer, adapter(&needs_key)])).await;
    assert_eq!(answer["errors"][0]["field"], "api_key", "{answer}");

    let mut broken = plain.clone();
    broken["source"] = json!("");
    for changes in [
        json!([adapter(&broken), indexer]),
        json!([indexer, adapter(&broken)]),
    ] {
        let (answer, indexers) = saved(changes).await;
        let errors = answer["errors"].as_array().expect("errors");
        assert!(
            !errors.is_empty() && errors.iter().all(|e| e["kind"] == "adapter"),
            "{answer}"
        );
        assert_eq!(indexers, json!([]), "{indexers}");
    }
}

/// One Adapter serves many Trackers: each has its own name and values, and a wrong value is
/// refused at its field.
#[tokio::test]
async fn two_trackers_share_an_adapter_each_with_its_own_name_and_values() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path());
    let mut shared = adapter("Example");
    shared["variables"] = json!([
        {"name": "zone", "label": "Time Zone", "default": "UTC"},
        {"name": "path", "label": "API Path", "example": "api"},
    ]);
    let tracker = |id: &str, more: Value| {
        let mut item = json!({"adapter": "shared", "url": "http://127.0.0.1:1/"});
        let more = more.as_object().expect("an object").clone();
        item.as_object_mut().expect("an object").extend(more);
        json!({"kind": "tracker", "id": id, "item": item})
    };
    let first = json!({"name": "First", "variables": {"path": "api"}});
    let changes = json!([
        {"kind": "adapter", "id": "shared", "item": shared},
        tracker("first", first),
        tracker("second", json!({"variables": {"path": "v2", "zone": "Asia/Shanghai"}})),
    ]);
    let answer = call(&app, "settings_save", json!({"config": changes})).await;
    assert_eq!(answer["errors"], json!([]), "{answer}");
    let listed = call(&app, "tracker_list", json!({})).await;
    let names: Vec<_> = (listed["trackers"].as_array().expect("trackers").iter())
        .map(|tracker| tracker["name"].as_str())
        .collect();
    assert_eq!(names, [Some("First"), Some("Example")], "{listed}");

    let wrong = json!([tracker("third", json!({"variables": {"zon": "UTC"}}))]);
    let answer = call(&app, "settings_save", json!({"config": wrong})).await;
    let fields: Vec<_> = (answer["errors"].as_array().expect("errors").iter())
        .map(|error| error["field"].as_str())
        .collect();
    assert_eq!(
        fields,
        [Some("variables.path"), Some("variables.zon")],
        "{answer}"
    );
}

/// #1177: a save that deletes or changes an Adapter is refused while a saved Indexer no longer
/// fits it, naming that Indexer, unless the save changes the Indexer too.
#[tokio::test]
async fn an_adapter_change_is_checked_against_its_saved_trackers() {
    let plain = adapter("Example");
    let mut needs_key = plain.clone();
    needs_key["variables"] = json!([{"name": "api_key", "label": "API Key", "secret": true}]);
    let adapter = |id: &str, item: &Value| json!({"kind": "adapter", "id": id, "item": item});
    let indexer = |item: Value| json!({"kind": "tracker", "id": "mine", "item": item});
    let using = |id: &str| json!({"adapter": id, "url": "http://127.0.0.1:1/"});
    // Saves the Adapter `id` and the Indexer `mine` using it, then sends `save`; answers each
    // refusal as "kind id field".
    let errors_after = async |id: &str, save: Value| {
        let dir = tempfile::tempdir().expect("temp dir");
        let app = start(dir.path());
        let first = json!([adapter(id, &plain), indexer(using(id))]);
        let answer = call(&app, "settings_save", json!({"config": first})).await;
        assert_eq!(answer["errors"], json!([]), "{answer}");
        let answer = call(&app, "settings_save", save).await;
        (answer["errors"].as_array().expect("errors").iter())
            .map(|e| [&e["kind"], &e["id"], &e["field"]].map(|v| v.as_str().unwrap_or("?")))
            .map(|e| e.join(" "))
            .collect::<Vec<_>>()
    };
    let deleted = adapter("example", &Value::Null);
    let changed = adapter("example", &needs_key);
    let none = Vec::<String>::new();

    let save = json!({"config": [deleted]});
    assert_eq!(
        errors_after("example", save).await,
        ["tracker mine adapter"]
    );
    let save = json!({"config": [changed]});
    assert_eq!(
        errors_after("example", save).await,
        ["tracker mine api_key"]
    );

    for config in [
        json!([deleted, indexer(Value::Null)]),
        json!([indexer(Value::Null), deleted]),
        json!([changed, indexer(Value::Null)]),
    ] {
        assert_eq!(
            errors_after("example", json!({"config": config})).await,
            none
        );
    }
    let mut keyed = using("example");
    keyed["api_key"] = json!("tracker.mine.api_key");
    let save = json!({
        "config": [changed, indexer(keyed)],
        "secrets": {"tracker.mine.api_key": "x"},
    });
    assert_eq!(errors_after("example", save).await, none);
}

/// #1820: removing an added Adapter a Tracker uses, even one that is off, is refused on that Tracker, and the
/// Adapter stays.
#[tokio::test]
async fn a_used_adapter_cannot_be_removed() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path());
    let tracker = json!({"kind": "tracker", "id": "quiet", "item": {
        "adapter": "example", "url": "http://127.0.0.1:1/", "on": false,
    }});
    let saved = json!([{"kind": "adapter", "id": "example", "item": adapter("Example")}, tracker]);
    let answer = call(&app, "settings_save", json!({"config": saved})).await;
    assert_eq!(answer["errors"], json!([]), "{answer}");

    let removed = json!([{"kind": "adapter", "id": "example", "item": null}]);
    let answer = call(&app, "settings_save", json!({"config": removed})).await;
    assert_eq!(
        answer["errors"],
        json!([{"kind": "tracker", "id": "quiet", "field": "adapter",
            "message": "uses example, which this save removes"}]),
        "{answer}"
    );
    assert_eq!(
        adapters_by_id(&app).await["example"]["used_by"],
        json!(["quiet"])
    );
}

/// An Adapter whose `parse` gives `listings` Listings on any page.
fn giving(listings: usize) -> Value {
    let listing = "#{ name: \"Lantern.Harbor.2022.1080p.WEB-DL-GRP\", \
        link: \"https://tracker.example/dl/1\", published_at: \"2024-12-06T18:43:40Z\" }";
    let source = format!(
        "fn feed_request(feed) {{ #{{ url: url(feed.url, \"rss\") }} }}\n\
         fn parse(response) {{ #{{ listings: [{}] }} }}\n",
        vec![listing; listings].join(", ")
    );
    json!({"name": "Example", "url": "https://tracker.example/", "source": source})
}

/// #1817: a save runs `adapter_check`. A failing fixture refuses the save while a Tracker that
/// is on uses the Adapter, with the check's problems; one no Tracker that is on uses saves, its
/// problems told. A source problem is refused either way.
#[tokio::test]
async fn a_failing_adapter_is_refused_over_one_an_on_tracker_uses_and_saved_when_unused() {
    let adapter = |item: &Value| json!({"kind": "adapter", "id": "example", "item": item});
    let tracker = |on: bool| {
        json!({"kind": "tracker", "id": "mine", "item": {
            "adapter": "example", "on": on, "url": "http://127.0.0.1:1/",
        }})
    };
    // Saves the Adapter with a fixture that wants a Listing, and `first`; answers the save of
    // an Adapter that gives none.
    let broken_after = async |first: Value| {
        let dir = tempfile::tempdir().expect("temp dir");
        let app = start(dir.path());
        let mut saved = vec![adapter(&giving(1))];
        saved.extend(first.as_array().cloned().unwrap_or_default());
        let answer = call(&app, "settings_save", json!({"config": saved})).await;
        assert_eq!(answer["errors"], json!([]), "{answer}");
        let page = json!({"function": "feed_request", "response": {
            "status": 200, "url": "https://tracker.example/rss", "headers": {}, "body": "",
        }});
        let kept = json!({"adapter": "example", "name": "feed", "expect": {"at_least": 1},
            "from": {"response": page}});
        call(&app, "adapter_fixture_keep", kept).await;
        call(
            &app,
            "settings_save",
            json!({"config": [adapter(&giving(0))]}),
        )
        .await
    };

    let refused = broken_after(json!([tracker(true)])).await;
    let error = &refused["errors"][0];
    assert_eq!(
        [&error["kind"], &error["id"], &error["field"]],
        [&json!("adapter"), &json!("example"), &json!("")],
        "{refused}"
    );
    assert_eq!(
        error["message"], "fixture feed: 0 Listings, expected at least 1 Listing",
        "{refused}"
    );
    assert_eq!(error["problems"][0]["got"], "0 Listings", "{refused}");
    assert_eq!(refused["config"], json!([]), "{refused}");

    for first in [json!([tracker(false)]), json!([])] {
        let saved = broken_after(first).await;
        assert_eq!(saved["errors"], json!([]), "{saved}");
        let written = &saved["config"][0];
        assert_eq!(written["action"], "update", "{saved}");
        assert_eq!(written["problems"][0]["at"], "fixture feed", "{saved}");
    }

    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path());
    let mut broken = giving(1);
    broken["source"] = json!("fn parse(response) {");
    let answer = call(&app, "settings_save", json!({"config": [adapter(&broken)]})).await;
    let problems = (answer["errors"].as_array().expect("errors").iter())
        .flat_map(|error| error["problems"].as_array().cloned().unwrap_or_default())
        .collect::<Vec<_>>();
    assert_eq!(problems[0]["kind"], "syntax", "{answer}");
    assert_eq!(problems[0]["line"], "fn parse(response) {", "{answer}");
}

/// #2477: a save that turns a Tracker on over a failing Adapter, or switches a Tracker that is
/// on to one, is refused on that Tracker with the check's problems. A Tracker that is off may
/// point at a failing Adapter, a save that fixes the Adapter may turn it on, and an edit to a
/// Tracker already on is not checked.
#[tokio::test]
async fn a_tracker_turned_on_or_switched_over_a_failing_adapter_is_refused() {
    let adapter = |id: &str, item: &Value| json!({"kind": "adapter", "id": id, "item": item});
    let tracker = |adapter: &str, on: bool| {
        json!({"kind": "tracker", "id": "mine", "item": {
            "adapter": adapter, "on": on, "url": "http://127.0.0.1:1/",
        }})
    };
    // A fixture on `failing`'s empty feed page that wants `at_least` Listings.
    let feed_fixture = |at_least: u32| {
        let page = json!({"function": "feed_request", "response": {
            "status": 200, "url": "https://tracker.example/rss", "headers": {}, "body": "",
        }});
        json!({"adapter": "failing", "name": "feed", "expect": {"at_least": at_least},
            "from": {"response": page}})
    };
    // `failing` keeps a fixture that wants a Listing and gives none; `passing` has no fixture.
    // The Tracker starts as `first`; answers the save of `then`.
    let save_after = async |first: Value, then: Value| {
        let dir = tempfile::tempdir().expect("temp dir");
        let app = start(dir.path());
        let saved = json!([
            adapter("failing", &giving(1)),
            adapter("passing", &giving(0))
        ]);
        let answer = call(&app, "settings_save", json!({"config": saved})).await;
        assert_eq!(answer["errors"], json!([]), "{answer}");
        call(&app, "adapter_fixture_keep", feed_fixture(1)).await;
        let broken = json!([adapter("failing", &giving(0)), first]);
        let answer = call(&app, "settings_save", json!({"config": broken})).await;
        assert_eq!(answer["errors"], json!([]), "{answer}");
        call(&app, "settings_save", json!({"config": then})).await
    };

    for (first, then) in [
        (tracker("failing", false), tracker("failing", true)),
        (tracker("passing", true), tracker("failing", true)),
    ] {
        let refused = save_after(first, json!([then])).await;
        let errors = refused["errors"].as_array().expect("errors");
        assert_eq!(errors.len(), 1, "{refused}");
        let error = &errors[0];
        assert_eq!(
            [&error["kind"], &error["id"], &error["field"]],
            [&json!("tracker"), &json!("mine"), &json!("adapter")],
            "{refused}"
        );
        assert_eq!(
            error["message"], "fixture feed: 0 Listings, expected at least 1 Listing",
            "{refused}"
        );
        assert_eq!(error["problems"][0]["got"], "0 Listings", "{refused}");
        assert_eq!(refused["config"], json!([]), "{refused}");
    }

    for (first, then) in [
        (tracker("passing", true), json!([tracker("failing", false)])),
        (
            tracker("passing", false),
            json!([tracker("failing", false)]),
        ),
        (tracker("failing", false), json!([tracker("passing", true)])),
        (
            tracker("failing", false),
            json!([tracker("failing", true), adapter("failing", &giving(1))]),
        ),
    ] {
        let saved = save_after(first, then).await;
        assert_eq!(saved["errors"], json!([]), "{saved}");
    }

    // A fixture kept after the Tracker went on fails with no save; the Tracker's next edit
    // stays its own.
    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path());
    let on = json!([adapter("failing", &giving(1)), tracker("failing", true)]);
    let answer = call(&app, "settings_save", json!({"config": on})).await;
    assert_eq!(answer["errors"], json!([]), "{answer}");
    call(&app, "adapter_fixture_keep", feed_fixture(2)).await;
    let mut edited = tracker("failing", true);
    edited["item"]["url"] = json!("http://127.0.0.1:2/");
    let answer = call(&app, "settings_save", json!({"config": [edited]})).await;
    assert_eq!(answer["errors"], json!([]), "{answer}");
}

/// #1817: a save that adds a host to an Adapter answers `hosts_added`; its `config_applied`
/// names the Caller and the hosts before and after, which Activity reads.
#[tokio::test]
async fn a_save_that_adds_a_host_names_it_and_activity_shows_it() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path());
    let caller = Caller::User(bowerbird_core::id::UserId::generate());
    let save = async |hosts: &[&str]| {
        let mut item = giving(0);
        item["hosts"] = json!(hosts);
        let input = json!({"config": [{"kind": "adapter", "id": "example", "item": item}]});
        let context = CallContext {
            caller: caller.clone(),
        };
        let answer =
            (app.registry.call(context, "settings_save", input).await).expect("operation answers");
        assert_eq!(answer["errors"], json!([]), "{answer}");
        answer["config"][0]["hosts_added"].clone()
    };

    assert_eq!(
        save(&["api.tracker.example"]).await,
        json!(["api.tracker.example"])
    );
    let added = save(&["api.tracker.example", "cdn.tracker.example"]).await;
    assert_eq!(added, json!(["cdn.tracker.example"]));
    assert_eq!(
        save(&["cdn.tracker.example"]).await,
        Value::Null,
        "none added"
    );

    let events = call(&app, "event_list", json!({"names": ["config_applied"]})).await;
    let applied = &events["items"][1];
    assert_eq!(applied["by"], caller.to_string(), "{applied}");
    assert_eq!(
        applied["changes"][0]["values"],
        json!([{"key": "hosts", "from": ["api.tracker.example"],
            "to": ["api.tracker.example", "cdn.tracker.example"]}]),
        "{applied}"
    );
}

/// #923: `adapter_list` says who saved an Adapter and when; one placed at setup has no saver
/// until a person edits it.
#[tokio::test]
async fn an_adapter_names_its_saver_and_one_placed_at_setup_has_none() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path());
    let email = "ada@example.com".parse().expect("email");
    let session = (app
        .auth
        .setup(email, Some("Ada".into()), "secret".into())
        .await)
        .expect("setup")
        .expect("no user yet");
    let ada = (app.auth.verify(&session).await)
        .expect("verify")
        .expect("signed in");
    let save = async |config: Value| {
        let context = CallContext {
            caller: ada.clone(),
        };
        let input = json!({ "config": config });
        let answer = (app.registry.call(context, "settings_save", input).await)
            .expect("settings_save answers");
        assert_eq!(answer["errors"], json!([]), "{answer}");
    };
    let adapters = async || {
        let listed = call(&app, "adapter_list", json!({})).await;
        (listed["adapters"].as_array().expect("adapters").iter())
            .map(|adapter| {
                (
                    adapter["id"].as_str().expect("id").to_owned(),
                    adapter.clone(),
                )
            })
            .collect::<std::collections::BTreeMap<String, Value>>()
    };

    save(json!([
        {"kind": "adapter", "id": "example-tracker", "item": adapter("Example Tracker")},
        {"kind": "adapter", "id": "example-form", "item": adapter("My Form")},
    ]))
    .await;
    let listed = adapters().await;
    for id in ["example-tracker", "example-form"] {
        let adapter = &listed[id];
        assert_eq!(
            adapter["by"],
            json!({"name": "Ada", "removed": false}),
            "{adapter}"
        );
        assert!(adapter["saved_at"].is_string(), "{adapter}");
    }
    assert_eq!(listed["example-form"]["name"], "My Form");
    let placed = &listed["example-token"];
    assert!(
        placed.get("by").is_none() && placed.get("saved_at").is_none(),
        "{placed}"
    );
    // #1813: the Adapters moved to `adapter_list`.
    let trackers = call(&app, "tracker_list", json!({})).await;
    assert_eq!(
        trackers
            .as_object()
            .map(|output| output.keys().collect::<Vec<_>>()),
        Some(vec![&"trackers".to_owned()]),
        "{trackers}"
    );
}

/// The listed Adapters by id.
async fn adapters_by_id(app: &crate::App) -> std::collections::BTreeMap<String, Value> {
    let listed = call(app, "adapter_list", json!({})).await;
    (listed["adapters"].as_array().expect("adapters").iter())
        .map(|adapter| {
            (
                adapter["id"].as_str().expect("id").to_owned(),
                adapter.clone(),
            )
        })
        .collect()
}

/// The shipped Adapters are placed at setup and a person's own from then on: an edit and a
/// removal both outlast a restart, and either can be undone from what Bowerbird ships.
#[tokio::test]
async fn a_shipped_adapter_is_placed_once_then_edited_removed_and_put_back() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path());
    let placed = adapters_by_id(&app).await;
    assert_eq!(placed.len(), bowerbird_indexers::SHIPPED.len());
    assert_eq!(placed["example-form"]["differs_from_shipped"], false);
    let fixtures = async |app: &crate::App, id: &str| {
        let listed = call(app, "adapter_fixture_list", json!({"adapter": id})).await;
        listed["fixtures"].as_array().expect("fixtures").len()
    };
    let shipped_fixtures = fixtures(&app, "example-token").await;
    assert!(shipped_fixtures > 5);

    let save = async |app: &crate::App, id: &str, item: Value| {
        let change = json!({"kind": "adapter", "id": id, "item": item});
        let answer = call(app, "settings_save", json!({"config": [change]})).await;
        assert_eq!(answer["errors"], json!([]), "{answer}");
    };
    save(&app, "example-form", adapter("My Form")).await;
    save(&app, "example-token", Value::Null).await;
    drop(app);

    let app = start(dir.path());
    let listed = adapters_by_id(&app).await;
    assert_eq!(listed["example-form"]["name"], "My Form");
    assert_eq!(listed["example-form"]["differs_from_shipped"], true);
    assert!(
        !listed.contains_key("example-token"),
        "it does not come back"
    );
    let answer = call(&app, "adapter_list", json!({})).await;
    assert_eq!(
        answer["not_in_config"][0]["id"], "example-token",
        "{answer}"
    );

    for id in ["example-form", "example-token"] {
        let contract = call(&app, "adapter_contract", json!({"shipped": id})).await;
        save(&app, id, contract["shipped_item"].clone()).await;
    }
    let listed = adapters_by_id(&app).await;
    assert_eq!(listed["example-form"]["differs_from_shipped"], false);
    assert_eq!(listed["example-token"]["differs_from_shipped"], false);
    assert_eq!(fixtures(&app, "example-token").await, shipped_fixtures);
}

/// An Adapter a person saved under an id Bowerbird ships, before or after it did, is the one
/// used, with no Hard error; removed, the shipped one does not take its place.
#[tokio::test]
async fn an_adapter_already_under_a_shipped_id_is_left_alone() {
    let dir = tempfile::tempdir().expect("temp dir");
    let text = adapter("My Form").to_string();
    hand_written(dir.path(), "adapters", "example-form", &text);
    // An older build wrote this key into a copy.
    let mut copy = adapter("My Copy");
    copy["based_on"] = json!({"id": "example-key", "hash": "0123abcd"});
    hand_written(dir.path(), "adapters", "form-copy", &copy.to_string());
    let app = start(dir.path());
    assert_eq!(hard_errors(&app).await, Vec::<String>::new());
    let listed = adapters_by_id(&app).await;
    assert_eq!(listed["example-form"]["name"], "My Form");
    assert_eq!(listed["form-copy"]["name"], "My Copy");
    assert!(listed.contains_key("example-key"), "the others are placed");
    let file = dir.path().join("state/config/adapters/example-form.yaml");
    assert_eq!(std::fs::read_to_string(file).expect("the file"), text);

    let configured = call(&app, "config_list", json!({"kind": "adapter"})).await;
    let mut item = (configured["kinds"][0]["items"]
        .as_array()
        .expect("items")
        .iter())
    .find(|item| item["id"] == "example-form")
    .expect("listed")["item"]
        .clone();
    item["name"] = json!("Edited");
    for item in [item, Value::Null] {
        let change = json!({"kind": "adapter", "id": "example-form", "item": item});
        let answer = call(&app, "settings_save", json!({"config": [change]})).await;
        assert_eq!(answer["errors"], json!([]), "{answer}");
    }
    drop(app);
    let app = start(dir.path());
    assert!(!adapters_by_id(&app).await.contains_key("example-form"));
}

/// #1818: `adapter_list` names every Tracker using an Adapter, on or off, and its check.
#[tokio::test]
async fn adapter_list_names_the_trackers_that_use_each() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path());
    let (on, mut secrets) = form_tracker();
    let mut off = on.clone();
    off["id"] = json!("off");
    off["item"]["on"] = json!(false);
    for name in ["username", "password"] {
        let secret = format!("tracker.off.{name}");
        off["item"][name] = json!(secret);
        secrets[secret] = json!("x");
    }
    let answer = call(
        &app,
        "settings_save",
        json!({"config": [on, off], "secrets": secrets}),
    )
    .await;
    assert_eq!(answer["errors"], json!([]), "{answer}");

    let listed = adapters_by_id(&app).await;
    assert_eq!(listed["example-form"]["used_by"], json!(["off", "ok"]));
    assert_eq!(listed["example-token"]["used_by"], json!([]));
    for (id, adapter) in &listed {
        assert_eq!(
            adapter["check"],
            json!({"passes": true, "total": 0}),
            "{id}"
        );
    }
}

async fn saving_under_new_is_refused(kind: &str, item: Value, secrets: Value) {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path());
    let change = json!({"kind": kind, "id": "new", "item": item});
    let answer = call(
        &app,
        "settings_save",
        json!({"config": [change], "secrets": secrets}),
    )
    .await;
    assert_eq!(
        answer["errors"],
        json!([{
            "kind": kind,
            "id": "new",
            "field": "",
            "message": "id `new` is reserved",
        }]),
        "{answer}"
    );
    let listed = call(&app, "config_list", json!({"kind": kind})).await;
    let items = listed["kinds"][0]["items"].as_array().expect("items");
    assert!(items.iter().all(|item| item["id"] != "new"), "{listed}");
}

#[tokio::test]
async fn an_adapter_saved_under_the_id_new_is_refused() {
    saving_under_new_is_refused("adapter", adapter("My Adapter"), json!({})).await;
}

#[tokio::test]
async fn a_tracker_saved_under_the_id_new_is_refused() {
    let (tracker, secrets) = form_tracker();
    saving_under_new_is_refused("tracker", tracker["item"].clone(), secrets).await;
}

#[tokio::test]
async fn a_profile_saved_under_the_id_new_is_refused() {
    let profile = json!({"levels": [{"resolution": "1080p", "target": "5GB/h"}]});
    saving_under_new_is_refused("profile", profile, json!({})).await;
}

/// #2219: no Title, and so no Want, is left on a Profile that is gone; once none has it, the
/// Profile is removed.
#[tokio::test]
async fn removing_a_profile_a_title_has_is_refused_and_the_title_keeps_it() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = crate::onboarding_steps::app_with_a_media_path(dir.path()).await;
    let profile = json!({"levels": [{"resolution": "1080p", "target": "5GB/h"}]});
    let save = async |item: Value| {
        let change = json!({"kind": "profile", "id": "kept", "item": item});
        call(&app, "settings_save", json!({"config": [change]})).await
    };
    assert_eq!(save(profile).await["errors"], json!([]));
    let ask = async |name: &str, profile: &str| {
        let input = json!({"kind": "film", "name": name, "year": 2001, "profile_id": profile});
        call(&app, "want_add", input).await
    };
    let first = ask("A Film", "kept").await;
    ask("Another Film", "kept").await;

    let answer = save(Value::Null).await;
    assert_eq!(
        answer["errors"],
        json!([{"kind": "profile", "id": "kept", "field": "",
            "message": "used by 2 Titles: A Film (2001), Another Film (2001)"}]),
        "{answer}"
    );
    let listed = call(&app, "profile_list", json!({})).await;
    assert_eq!(listed["titles"]["kept"], 2, "{listed}");
    let id = &first["title"]["id"];
    let title = call(&app, "title_get", json!({"title_id": id})).await;
    assert_eq!(title["title"]["profile_id"], "kept", "{title}");

    ask("A Film", "1080p-compressed").await;
    ask("Another Film", "1080p-compressed").await;
    let answer = save(Value::Null).await;
    assert_eq!(answer["errors"], json!([]), "{answer}");
    assert_eq!(answer["config"][0]["action"], "delete", "{answer}");
}

/// A renamed Profile keeps its Titles and stays the caller's default, through a restart.
#[tokio::test]
async fn a_renamed_profile_keeps_its_titles_and_the_default() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = crate::onboarding_steps::app_with_a_media_path(dir.path()).await;
    // Out of resolution order: a save keeps the order written.
    let levels = json!([{"resolution": "720p", "target": "2GB/h"}, {"resolution": "2160p"}]);
    let profile = json!({"levels": levels});
    let added = json!({"email": "ada@example.com", "password": "secret horse"});
    let user = call(&app, "user_add", added).await;
    let caller = Caller::User(serde_json::from_value(user["id"].clone()).expect("user id"));
    let call = async |app: &crate::App, name: &str, input: Value| {
        let context = CallContext {
            caller: caller.clone(),
        };
        let answer = app.registry.call(context, name, input).await;
        answer.expect("operation answers")
    };
    let rename = |from: &str, to: &str| json!({"config": [{"kind": "profile", "id": to, "item": profile, "renamed_from": from}]});
    let kept = json!({"config": [{"kind": "profile", "id": "kept", "item": profile}]});
    assert_eq!(call(&app, "settings_save", kept).await["errors"], json!([]));
    let film = json!({"kind": "film", "name": "A Film", "year": 2001, "profile_id": "kept"});
    let asked = call(&app, "want_add", film).await;
    let title_id = asked["title"]["id"].clone();
    call(&app, "new_want_profile_set", json!({"profile_id": "kept"})).await;

    for (from, to, field, message) in [
        ("kept", "1080p-compressed", "", "taken"),
        ("kept", "kept", "", "taken"),
        ("gone", "mine", "renamed_from", "no such item"),
    ] {
        let answer = call(&app, "settings_save", rename(from, to)).await;
        assert_eq!(
            refusals(&answer),
            [(field.to_owned(), message.to_owned())],
            "{from} to {to}: {answer}"
        );
    }

    let answer = call(&app, "settings_save", rename("kept", "mine")).await;
    assert_eq!(answer["errors"], json!([]), "{answer}");
    drop(app);
    let app = start(dir.path());
    let listed = call(&app, "profile_list", json!({})).await;
    assert_eq!(listed["titles"], json!({"mine": 1}), "{listed}");
    assert_eq!(listed["new_want_profile_id"], "mine", "{listed}");
    let found = |id: &str| {
        let profiles = listed["profiles"].as_array().expect("profiles").iter();
        let mut named = profiles.filter(|profile| profile["id"] == id);
        named.next().cloned()
    };
    assert_eq!(found("kept"), None, "{listed}");
    assert_eq!(found("mine").expect("renamed")["item"]["levels"], levels);
    let title = call(&app, "title_get", json!({"title_id": title_id})).await;
    assert_eq!(title["title"]["profile_id"], "mine", "{title}");
}

/// #2286: the Library's `profile_for_files_found_on_disk` always names a Profile. A save naming none is
/// refused, so is removing the one it names, and a file naming none is refused at start.
#[tokio::test]
async fn profile_for_files_found_on_disk_never_names_a_removed_profile() {
    let dir = tempfile::tempdir().expect("temp dir");
    let films = dir.path().join("films");
    std::fs::create_dir_all(&films).expect("folder");
    let app = start(dir.path());
    let profile = json!({"levels": [{"resolution": "1080p", "target": "5GB/h"}]});
    let library = |adopted: &str| {
        json!({"media_paths": [{"id": "films", "path": films, "placement": [{"kind": "film"}]}],
            "default_for_films": "films", "default_for_shows": "films", "profile_for_files_found_on_disk": adopted})
    };
    let save = async |kind: &str, id: &str, item: Value| {
        let change = json!({"kind": kind, "id": id, "item": item});
        call(&app, "settings_save", json!({"config": [change]})).await
    };
    let no_profile = json!([{"kind": "library", "id": "library", "field": "profile_for_files_found_on_disk",
        "message": "no such Profile"}]);

    let answer = save("library", "library", library("made-up")).await;
    assert_eq!(answer["errors"], no_profile, "{answer}");

    assert_eq!(
        save("profile", "kept", profile.clone()).await["errors"],
        json!([])
    );
    let answer = save("library", "library", library("kept")).await;
    assert_eq!(answer["errors"], json!([]), "{answer}");
    let answer = save("profile", "kept", Value::Null).await;
    let names_it = json!([{"kind": "library", "id": "library", "field": "profile_for_files_found_on_disk",
        "message": "the Library's profile_for_files_found_on_disk names it"}]);
    assert_eq!(answer["errors"], names_it, "{answer}");
    let listed = call(&app, "profile_list", json!({})).await;
    let ids: Vec<&Value> = (listed["profiles"].as_array().expect("profiles").iter())
        .map(|profile| &profile["id"])
        .collect();
    assert!(ids.contains(&&json!("kept")), "{listed}");
    let refused = json!({"kept": ["the Library's profile_for_files_found_on_disk names it"]});
    assert_eq!(listed["remove_refused"], refused, "{listed}");

    // Removed with the Library moved off it in the same save.
    let both = json!({"config": [
        {"kind": "profile", "id": "kept", "item": null},
        {"kind": "library", "id": "library", "item": library("1080p-compressed")},
    ]});
    let answer = call(&app, "settings_save", both).await;
    assert_eq!(answer["errors"], json!([]), "{answer}");

    let restarted = tempfile::tempdir().expect("temp dir");
    let yaml = format!(
        "media_paths: [{{id: films, path: {}, placement: [{{kind: film}}]}}]\n\
         default_for_films: films\ndefault_for_shows: films\nprofile_for_files_found_on_disk: made-up\n",
        films.display()
    );
    hand_written(restarted.path(), "library", "library", &yaml);
    let app = start(restarted.path());
    let listed = call(&app, "config_list", json!({"kind": "library"})).await;
    let errors = &listed["kinds"][0]["items"][0]["errors"];
    assert_eq!(
        errors,
        &json!([{"field": "profile_for_files_found_on_disk", "message": "no such Profile"}]),
        "{listed}"
    );
}

/// #2310: profile_list says why removing a Profile is refused in the save's own words, and
/// nothing for one a save removes.
#[tokio::test]
async fn profile_list_serves_the_refusal_the_save_gives() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = crate::onboarding_steps::app_with_a_media_path(dir.path()).await;
    let profile = json!({"levels": [{"resolution": "1080p", "target": "5GB/h"}]});
    let change = |id: &str, item: &Value| json!({"kind": "profile", "id": id, "item": item});
    let save =
        async |changes: Vec<Value>| call(&app, "settings_save", json!({"config": changes})).await;
    let saved = save(vec![change("kept", &profile)]).await;
    assert_eq!(saved["errors"], json!([]), "{saved}");
    let ask = async |profile: &str| {
        let input = json!({"kind": "film", "name": "A Film", "year": 2001, "profile_id": profile});
        call(&app, "want_add", input).await
    };
    let refused = async || call(&app, "profile_list", json!({})).await["remove_refused"].clone();
    // A shipped one is refused as any other.
    for used in ["kept", "1080p-compressed"] {
        ask(used).await;
        let said = save(vec![change(used, &Value::Null)]).await;
        let message = &said["errors"][0]["message"];
        assert_eq!(message, "used by 1 Title: A Film (2001)", "{said}");
        assert_eq!(refused().await, json!({used: [message]}));
    }
    let said = save(vec![change("kept", &Value::Null)]).await;
    assert_eq!(said["errors"], json!([]), "{said}");
}

/// Invariant 6, #933: no URL field, of a Config kind or of settings, keeps a credential in
/// its userinfo or query, whether it comes by a save or is found in a file at start, and no
/// refusal answers any part of it back.
#[tokio::test]
async fn a_url_carrying_a_credential_is_refused_unechoed() {
    const SECRET: &str = "madeUpPasskey42";
    let carrying = [
        format!("https://someone:{SECRET}@tracker.example/"),
        format!("https://tracker.example/rss?passkey={SECRET}"),
    ];
    let items = |url: &str| {
        [
            (
                "tracker",
                "trackers",
                json!({"adapter": "example-form", "url": url}),
            ),
            (
                "adapter",
                "adapters",
                json!({"url": url, "source": "return {}"}),
            ),
            (
                "jellyfin_sink",
                "jellyfin_sinks",
                json!({"url": url, "api_key": "jellyfin_sink.j.api_key"}),
            ),
        ]
    };
    let unechoed = |answer: &Value| assert!(!answer.to_string().contains(SECRET), "{answer}");
    let fields = |errors: &Value| -> Vec<String> {
        (errors.as_array().expect("errors").iter())
            .map(|error| error["field"].as_str().unwrap_or("").to_owned())
            .collect()
    };

    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path());
    for url in &carrying {
        for (kind, _, item) in items(url) {
            let change = json!({"kind": kind, "id": "j", "item": item});
            let answer = call(&app, "settings_save", json!({"config": [change]})).await;
            assert!(
                fields(&answer["errors"]).iter().any(|f| f == "url"),
                "{kind}: {answer}"
            );
            unechoed(&answer);
        }
        let answer = call(
            &app,
            "settings_save",
            json!({"values": {"qbittorrent.url": url}}),
        )
        .await;
        assert_eq!(fields(&answer["errors"]), ["qbittorrent.url"], "{answer}");
        unechoed(&answer);
    }
    let clean = json!({"kind": "jellyfin_sink", "id": "j", "item": {"url": "http://127.0.0.1:1/jellyfin", "api_key": "jellyfin_sink.j.api_key"}});
    let answer = call(
        &app,
        "settings_save",
        json!({"config": [clean], "values": {"qbittorrent.url": "http://127.0.0.1:1/qbt"}, "secrets": {"jellyfin_sink.j.api_key": "x"}}),
    )
    .await;
    assert_eq!(
        answer["errors"],
        json!([]),
        "a clean URL with a path saves: {answer}"
    );
    drop(app);

    // At start each file is refused and listed, never answered back.
    for url in &carrying {
        let dir = tempfile::tempdir().expect("temp dir");
        for (_, folder, item) in items(url) {
            // JSON is YAML.
            hand_written(dir.path(), folder, "j", &item.to_string());
        }
        let app = start(dir.path());
        for (kind, _, _) in items(url) {
            let listed = call(&app, "config_list", json!({"kind": kind})).await;
            let items = listed["kinds"][0]["items"].as_array().expect("items");
            let item = items.iter().find(|item| item["id"] == "j").expect("j");
            assert!(
                fields(&item["errors"]).iter().any(|f| f == "url"),
                "{kind}: {listed}"
            );
            unechoed(&listed);
        }
    }

    // A settings file holding one stops the start, naming the key.
    for url in &carrying {
        for (key, yaml) in [
            ("qbittorrent.url", format!("qbittorrent:\n  url: '{url}'\n")),
            (
                "server.public_url",
                format!("server:\n  public_url: '{url}'\n"),
            ),
            (
                "auth.oidc.issuer",
                format!(
                    "auth:\n  oidc:\n    issuer: '{url}'\n    client_id: c\n    client_secret: auth.oidc.client_secret\n"
                ),
            ),
        ] {
            let dir = tempfile::tempdir().expect("temp dir");
            let state = dir.path().join("state");
            std::fs::create_dir_all(&state).expect("state folder");
            std::fs::write(state.join(bowerbird_settings::SETTINGS_FILE), yaml)
                .expect("settings.yaml");
            let error = match crate::try_app_in(dir.path(), crate::SourceConstants::default()) {
                Ok(_) => panic!("{key} started"),
                Err(error) => format!("{error:#}"),
            };
            assert!(error.contains(key), "{error}");
            assert!(!error.contains(SECRET), "{error}");
        }
    }
}

/// #1224: the old kind is gone, with no alias.
#[tokio::test]
async fn the_old_indexer_kind_is_unknown() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path());
    let (mut old, _) = form_tracker();
    old["kind"] = json!("indexer");
    let answer = call(&app, "settings_save", json!({"config": [old]})).await;
    let message = answer["errors"][0]["message"].as_str().unwrap_or_default();
    assert!(
        message.starts_with("unknown config kind indexer;"),
        "{answer}"
    );
}

/// #1212, #1213, #1281: a key names no unit; a length of time is a Span, a size per hour a Rate,
/// a share a Percent and a count per time a Frequency.
#[tokio::test]
async fn no_setting_or_config_key_ends_in_a_unit() {
    fn keys(field: &Value, out: &mut Vec<String>) {
        if let Some(key) = field["key"].as_str() {
            out.push(key.to_owned());
        }
        for child in field["fields"].as_array().into_iter().flatten() {
            keys(child, out);
        }
        if field["item"].is_object() {
            keys(&field["item"], out);
        }
    }
    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path());
    let settings = call(&app, "settings_get", json!({})).await;
    let schema = call(&app, "config_schema", json!({})).await;
    let mut all = Vec::new();
    for field in settings["fields"].as_array().expect("fields") {
        keys(field, &mut all);
    }
    for (kind, fields) in schema["fields"].as_object().expect("fields") {
        for field in fields.as_array().expect("a kind's fields") {
            let mut inner = Vec::new();
            keys(field, &mut inner);
            all.extend(inner.into_iter().map(|key| format!("{kind}: {key}")));
        }
    }
    assert!(
        all.iter()
            .any(|key| key == "schedules.ask_if_still_wanted_after"),
        "{all:?}"
    );
    assert!(
        all.iter().any(|key| key == "scoring.wait_for_better"),
        "{all:?}"
    );
    assert!(all.iter().any(|key| key == "profile: max"), "{all:?}");
    assert!(
        all.iter().any(|key| key == "tracker: rate_limit.daily"),
        "{all:?}"
    );
    let units = [
        "ms", "seconds", "secs", "minutes", "hours", "days", "weeks", "bytes", "kb", "mb", "gb",
        "tb", "kib", "mib", "gib", "tib", "percent", "pct", "second", "minute", "hour", "day",
    ];
    let with_unit: Vec<&String> = all
        .iter()
        .filter(|key| {
            let last = key.rsplit(['.', ' ']).next().unwrap_or(key);
            last.split('_').skip(1).any(|word| units.contains(&word))
        })
        .collect();
    assert!(with_unit.is_empty(), "{with_unit:?}");
}

/// A Profile an older build wrote with `tolerance_percent` and a Level's
/// `min_gb_per_hour` loads meaning the same.
#[tokio::test]
async fn an_old_profile_loads_meaning_the_same() {
    let dir = tempfile::tempdir().expect("temp dir");
    hand_written(
        dir.path(),
        "profiles",
        "old",
        "levels:\n- resolution: 1080p\n  min_gb_per_hour: 0.7\n  target_gb_per_hour: 4\n\
         tolerance_percent: 15\n",
    );
    let app = start(dir.path());
    let listed = call(&app, "config_list", json!({"kind": "profile"})).await;
    let items = listed["kinds"][0]["items"].as_array().expect("items");
    let item = (items.iter().find(|item| item["id"] == "old")).expect("old listed");
    assert_eq!(item["errors"], json!([]), "{listed}");
    assert_eq!(item["item"]["tolerance"], "15%", "{listed}");
    assert_eq!(
        item["item"]["levels"],
        json!([{"resolution": "1080p", "min": "700MB/h", "target": "4GB/h"}])
    );
}

/// #1239: the Shadow connection is kept, its keys as Secrets under `compare.`, never shown.
#[tokio::test]
async fn a_stored_sonarr_and_radarr_keep_their_keys_as_secrets_never_shown() {
    const KEY: &str = "made-up-arr-key-1239";
    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path());
    let save = json!({
        "values": {
            "compare.sonarr.url": "http://sonarr:8989",
            "compare.sonarr.api_key": "compare.sonarr.api_key",
            "compare.radarr.url": "http://radarr:7878",
            "compare.radarr.api_key": "compare.radarr.api_key",
        },
        "secrets": {"compare.sonarr.api_key": KEY, "compare.radarr.api_key": KEY},
    });
    let answer = call(&app, "settings_save", save).await;
    assert_eq!(answer["errors"], json!([]), "{answer}");
    drop(app);
    let restarted = start(dir.path());
    let view = call(&restarted, "settings_get", json!({})).await;
    let compare = &view["values"]["compare"];
    assert_eq!(compare["sonarr"]["api_key"], "compare.sonarr.api_key");
    assert_eq!(compare["radarr"]["url"], "http://radarr:7878");
    let secrets = call(&restarted, "secret_list", json!({})).await;
    let names: Vec<&str> = (secrets["secrets"].as_array().expect("secrets").iter())
        .filter_map(|secret| secret["name"].as_str())
        .filter(|name| name.starts_with("compare."))
        .collect();
    assert_eq!(names, ["compare.radarr.api_key", "compare.sonarr.api_key"]);
    for text in [answer.to_string(), view.to_string(), secrets.to_string()] {
        assert!(!text.contains(KEY), "echoed: {text}");
    }
}

/// #1239: an address carrying a login or a query is refused without echoing it, and either
/// half of a connection alone is refused naming the other.
#[tokio::test]
async fn a_compare_connection_half_given_or_carrying_a_key_is_refused() {
    const CARRIED: &str = "made-up-carried-1239";
    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path());
    let save = json!({
        "values": {
            "compare.sonarr.url": format!("http://sonarr:8989/?apikey={CARRIED}"),
            "compare.sonarr.api_key": "compare.sonarr.api_key",
            "compare.radarr.url": format!("http://u:{CARRIED}@radarr:7878"),
            "compare.radarr.api_key": "compare.radarr.api_key",
        },
        "secrets": {"compare.sonarr.api_key": "x", "compare.radarr.api_key": "x"},
    });
    let answer = call(&app, "settings_save", save).await;
    let fields: Vec<&str> = (answer["errors"].as_array().expect("errors").iter())
        .filter_map(|error| error["field"].as_str())
        .collect();
    assert_eq!(
        fields,
        ["compare.sonarr.url", "compare.radarr.url"],
        "{answer}"
    );
    assert!(!answer.to_string().contains(CARRIED), "echoed: {answer}");

    let half = json!({"values": {"compare.sonarr.url": "http://sonarr:8989"}});
    let answer = call(&app, "settings_save", half).await;
    assert_eq!(
        answer["errors"][0]["field"], "compare.sonarr.api_key",
        "{answer}"
    );
    let other_half = json!({
        "values": {"compare.radarr.api_key": "compare.radarr.api_key"},
        "secrets": {"compare.radarr.api_key": "x"},
    });
    let answer = call(&app, "settings_save", other_half).await;
    assert_eq!(
        answer["errors"][0]["field"], "compare.radarr.url",
        "{answer}"
    );
}

/// #1226: a Tracker's `seeding` saves and lists as sent; `tracker_list` serves the rule
/// Bowerbird follows, Unmanaged when it has none or `managed` is off.
#[tokio::test]
async fn a_trackers_seeding_rule_saves_as_sent() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path());
    let (mut tracker, secrets) = form_tracker();
    let seeding = json!({"managed": true, "ratio": 2.0, "seed_time": "5d", "remove_when": "all"});
    tracker["item"]["seeding"] = seeding.clone();
    let save = json!({"config": [tracker.clone()], "secrets": secrets});
    let answer = call(&app, "settings_save", save).await;
    assert_eq!(answer["errors"], json!([]), "{answer}");
    let listed = call(&app, "config_list", json!({"kind": "tracker"})).await;
    let saved = &listed["kinds"][0]["items"][0]["item"]["seeding"];
    assert_eq!(saved, &seeding, "{listed}");
    let listed = call(&app, "tracker_list", json!({})).await;
    assert_eq!(listed["trackers"][0]["seeding"], seeding, "{listed}");

    let unmanaged = json!({"managed": false});
    for (step, rule) in [
        ("none", Value::Null),
        ("off", json!({"managed": false, "ratio": 2.0})),
    ] {
        tracker["item"]["seeding"] = rule;
        let answer = call(&app, "settings_save", json!({"config": [tracker.clone()]})).await;
        assert_eq!(answer["errors"], json!([]), "{step}: {answer}");
        let listed = call(&app, "tracker_list", json!({})).await;
        let served = &listed["trackers"][0]["seeding"];
        assert_eq!(served, &unmanaged, "{step}: {listed}");
    }
    let listed = call(&app, "config_list", json!({"kind": "tracker"})).await;
    let kept = &listed["kinds"][0]["items"][0]["item"]["seeding"]["ratio"];
    assert_eq!(kept, 2.0, "kept while off: {listed}");

    // The page draws each one as its own kind of field.
    let schema = call(&app, "config_schema", json!({"kind": "tracker"})).await;
    let fields = schema["fields"]["tracker"].to_string();
    for key in ["managed", "ratio", "seed_time", "remove_when"] {
        assert!(
            fields.contains(&format!("\"seeding.{key}\"")),
            "{key}: {fields}"
        );
    }
    assert!(!fields.contains(r#""shape":"any""#), "{fields}");
}

/// #1226: each refused `seeding` names its field and what it takes; Managed with nothing
/// checked is refused (#1217), and `0s` is how to say at once.
#[tokio::test]
async fn a_trackers_seeding_rule_is_refused_beside_its_field() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path());
    let (mut tracker, secrets) = form_tracker();
    let nothing_checked = "needs a ratio or a seed_time";
    for (seeding, field, takes) in [
        (
            json!({"managed": true, "seed_time": 5}),
            "seeding.seed_time",
            bowerbird_core::Span::EXPECTS,
        ),
        (
            json!({"managed": true, "seed_time": "5"}),
            "seeding.seed_time",
            bowerbird_core::Span::EXPECTS,
        ),
        (
            json!({"managed": true, "ratio": 0}),
            "seeding.ratio",
            "above 0",
        ),
        (
            json!({"managed": false, "ratio": -1}),
            "seeding.ratio",
            "above 0",
        ),
        (json!({"managed": true}), "seeding.managed", nothing_checked),
        (
            json!({"managed": true, "remove_when": "all"}),
            "seeding.managed",
            nothing_checked,
        ),
    ] {
        tracker["item"]["seeding"] = seeding.clone();
        let save = json!({"config": [tracker.clone()], "secrets": secrets.clone()});
        let answer = call(&app, "settings_save", save).await;
        assert_eq!(
            answer["errors"].as_array().map(Vec::len),
            Some(1),
            "{seeding}: {answer}"
        );
        let error = &answer["errors"][0];
        assert_eq!(error["field"], field, "{seeding}: {answer}");
        let message = error["message"].as_str().unwrap_or_default();
        assert!(message.contains(takes), "{seeding}: {answer}");
    }
    let listed = call(&app, "config_list", json!({"kind": "tracker"})).await;
    assert_eq!(listed["kinds"][0]["items"], json!([]), "{listed}");

    tracker["item"]["seeding"] = json!({"managed": true, "seed_time": "0s"});
    let save = json!({"config": [tracker], "secrets": secrets});
    let answer = call(&app, "settings_save", save).await;
    assert_eq!(answer["errors"], json!([]), "at once: {answer}");
}

/// Invariant 7: the mode is read once at start, so saving it restarts `serve`; a store with
/// no saved mode runs Active.
#[tokio::test]
async fn a_saved_mode_restarts_serve_and_the_next_start_runs_in_it() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path());
    let info = call(&app, "system_info", json!({})).await;
    assert_eq!(info["mode"], "active", "{info}");
    let serve = app.saved.restart();

    let refused = call(
        &app,
        "settings_save",
        json!({"values": {"server.mode": "passive"}}),
    )
    .await;
    assert_eq!(
        refused["errors"],
        json!([{"field": "server.mode", "id": null, "kind": null, "message": "one of active, shadow"}]),
        "{refused}"
    );
    assert!(serve.borrow().is_none());

    let answer = call(
        &app,
        "settings_save",
        json!({"values": {"server.mode": "shadow"}}),
    )
    .await;
    assert_eq!(answer["errors"], json!([]), "{answer}");
    assert_eq!(answer["restarting"], true);
    let info = call(&app, "system_info", json!({})).await;
    assert_eq!(info["mode"], "active", "the running process keeps its mode");

    drop((serve, app));
    let restarted = start(dir.path());
    let info = call(&restarted, "system_info", json!({})).await;
    assert_eq!(info["mode"], "shadow", "{info}");
}

/// #1263: setup's Start in Shadow is one save of the mode and the Compare connection, and the
/// next start runs in Shadow holding both.
#[tokio::test]
async fn setup_started_in_shadow_keeps_its_mode_and_connection_after_the_restart() {
    const KEY: &str = "made-up-arr-key-1263";
    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path());
    let serve = app.saved.restart();
    // As `startInShadow` (ui/src/compare-connection.ts) sends it, with Radarr alone given.
    let save = json!({
        "values": {
            "server.mode": "shadow",
            "compare.radarr.url": "http://radarr:7878",
            "compare.radarr.api_key": "compare.radarr.api_key",
        },
        "secrets": {"compare.radarr.api_key": KEY},
    });
    let answer = call(&app, "settings_save", save).await;
    assert_eq!(answer["errors"], json!([]), "{answer}");
    assert_eq!(answer["restarting"], true, "{answer}");
    assert!(serve.borrow().is_some(), "the save restarts serve");

    drop((serve, app));
    let restarted = start(dir.path());
    let info = call(&restarted, "system_info", json!({})).await;
    assert_eq!(info["mode"], "shadow", "{info}");
    let view = call(&restarted, "settings_get", json!({})).await;
    let compare = &view["values"]["compare"];
    assert_eq!(compare["radarr"]["url"], "http://radarr:7878", "{view}");
    assert_eq!(compare["radarr"]["api_key"], "compare.radarr.api_key");
    let secrets = call(&restarted, "secret_list", json!({})).await;
    let names: Vec<&str> = (secrets["secrets"].as_array().expect("secrets").iter())
        .filter_map(|secret| secret["name"].as_str())
        .filter(|name| name.starts_with("compare."))
        .collect();
    assert_eq!(names, ["compare.radarr.api_key"], "{secrets}");
    for text in [answer.to_string(), view.to_string(), secrets.to_string()] {
        assert!(!text.contains(KEY), "echoed: {text}");
    }
}

/// The table in docs/architecture/settings.md is what a person reads of which keys a save
/// restarts for and which none changes: every `RESTART` and `PINNED` entry with its reason,
/// and nothing else.
#[tokio::test]
async fn restart_list_matches_the_docs() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path());
    let running = app.saved.running();
    let mut code: Vec<(String, &str, String)> = Vec::new();
    for (key, why) in &running.restarts {
        code.push((key.clone(), "restart", why.clone()));
    }
    for (key, why) in &running.pinned {
        let set_by_environment = matches!(
            running.origins.get(key),
            Some(bowerbird_settings::Origin::Environment(_))
        );
        if !set_by_environment {
            code.push((key.clone(), "next start; pinned", why.clone()));
        }
    }
    code.sort();
    for (key, _, why) in &code {
        let length = why.chars().count();
        assert!((1..=60).contains(&length), "{key}: {length} characters");
    }

    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/architecture/settings.md");
    let text = std::fs::read_to_string(path).expect("settings.md");
    let (_, entry) = (text.split_once("### A save applies live")).expect("the entry");
    let entry = entry.split("\n### ").next().unwrap_or_default();
    let mut docs: Vec<(String, &str, String)> = (entry.lines())
        .filter(|line| line.starts_with("| `"))
        .filter_map(|line| {
            let cells: Vec<&str> = line.trim_matches('|').split('|').map(str::trim).collect();
            let [key, applies, why] = cells.as_slice() else {
                return None;
            };
            Some((
                key.trim_matches('`').to_owned(),
                *applies,
                (*why).to_owned(),
            ))
        })
        .collect();
    docs.sort();
    assert_eq!(docs, code);
}

fn saveable_leaves(fields: &[bowerbird_settings::Field], out: &mut Vec<String>) {
    for field in fields {
        if !field.fields.is_empty() {
            saveable_leaves(&field.fields, out);
        } else if field.pinned.is_none() && field.restarts.is_none() {
            out.push(field.key.clone());
        }
    }
}

/// A key on no restart or pinned list applies at once. Each row of `live` saves one; a
/// saveable key with no row fails here, so a new key is placed on purpose.
#[tokio::test]
async fn a_live_key_saved_restarts_nothing() {
    // #1304 to #1308 add a row for each key they take off the restart list.
    let live: Vec<(&str, Value)> = vec![
        // The Secret `qbittorrent.password` is set below, so a user name comes first.
        ("qbittorrent.username", json!("operator")),
        ("qbittorrent.url", json!("http://127.0.0.1:1/")),
        ("qbittorrent.password", json!("qbittorrent.password")),
        ("qbittorrent.category", json!("films")),
        ("qbittorrent.save_path", json!("/downloads")),
        (
            "qbittorrent.path_mappings",
            json!([{"client": "/downloads", "local": "/data"}]),
        ),
        ("storage.delete_files_of_removed_titles", json!(false)),
        ("storage.allow_unchecked_files", json!(true)),
        (
            "engine.languages",
            json!([{ "language": "original", "points": 100 }, { "language": "hungarian", "points": 50 }]),
        ),
        ("scoring.wait_for_better", json!("2h")),
        ("scoring.level", json!(4000)),
        ("scoring.on_target", json!(900)),
        ("scoring.full_season", json!(800)),
        ("scoring.hdr", json!(250)),
        ("scoring.dolby_vision", json!(0)),
        ("scoring.hdr10_plus", json!(-10)),
        ("scoring.recorded_from_tv", json!(-400)),
        ("scoring.upscaled", json!(-900)),
        ("scoring.films_upgrade_threshold", json!(250)),
        ("scoring.shows_upgrade_threshold", json!(50)),
        ("matching.skip_names_in_other_languages", json!(false)),
        ("matching.refuse_unrelated_name", json!(false)),
        ("matching.refuse_replacement_of_other_length", json!(false)),
        ("matching.refuse_one_disc_of_a_set", json!(false)),
        ("matching.refuse_film_under_half_length", json!(false)),
        ("downloads.replace_not_started_after", json!("2d")),
        ("downloads.replace_stalled_after", json!("1d")),
        ("schedules.ask_if_still_wanted_after", json!("7d")),
        ("pruning.keep_activity", json!("30d")),
        ("pruning.keep_jobs", json!("30d")),
        ("compare.sonarr.url", json!("http://sonarr:8990")),
        // A key's value names a Secret; swapping the two names is a change.
        ("compare.sonarr.api_key", json!("compare.radarr.api_key")),
        ("compare.radarr.url", json!("http://radarr:7879")),
        ("compare.radarr.api_key", json!("compare.sonarr.api_key")),
        ("auth.token_lifetime", json!("30d")),
        // Off needs `auth.oidc`, a restart key: on is the save here.
        ("auth.password.enabled", json!(true)),
        ("auth.password.tries", json!("20/m")),
        ("auth.password.hourly_tries", json!("200/h")),
        ("metadata.films", json!("tmdb")),
        ("metadata.shows", json!("tmdb")),
        ("metadata.relay_url", json!("https://relay.example.org")),
        ("tmdb.api_key", json!("tmdb.api_key")),
        ("tmdb.rate_limit.calls", json!("60/m")),
        ("tmdb.rate_limit.at_once", json!(10)),
        ("tmdb.rate_limit.daily", json!("1000/d")),
        ("tvdb.api_key", json!("tvdb.api_key")),
        ("tvdb.pin", json!("tvdb.pin")),
        ("server.log_level", json!("debug")),
        ("server.metrics", json!(false)),
        ("appearance.theme", json!("amber_terminal")),
        // Needs `server.public_url`, a restart key: the file sets it.
        ("server.lets_encrypt_email", json!("you@example.com")),
    ];
    let dir = tempfile::tempdir().expect("temp dir");
    let state = dir.path().join("state");
    std::fs::create_dir_all(&state).expect("state folder");
    let file = "server:\n  public_url: https://bowerbird.example.com\n";
    std::fs::write(state.join(bowerbird_settings::SETTINGS_FILE), file).expect("settings.yaml");
    let app = start(dir.path());
    // A connection is saved whole, so the rows above change one half of a stored one.
    let compare = json!({
        "values": {
            "compare.sonarr.url": "http://sonarr:8989",
            "compare.sonarr.api_key": "compare.sonarr.api_key",
            "compare.radarr.url": "http://radarr:7878",
            "compare.radarr.api_key": "compare.radarr.api_key",
        },
        "secrets": {"compare.sonarr.api_key": "x", "compare.radarr.api_key": "x"},
    });
    let answer = call(&app, "settings_save", compare).await;
    assert_eq!(answer["errors"], json!([]), "{answer}");
    let serve = app.saved.restart();
    let mut saveable = Vec::new();
    saveable_leaves(&app.saved.view().expect("view").fields, &mut saveable);
    let unlisted: Vec<&String> = (saveable.iter())
        .filter(|key| !live.iter().any(|(listed, _)| listed == key))
        .collect();
    assert!(unlisted.is_empty(), "no row in `live`: {unlisted:?}");
    // Rows may name only a Secret that is set. #1375: a Rate limit key saved alone needs its
    // group in the file.
    let secrets = json!({
        "qbittorrent.password": "x",
        "tmdb.api_key": "z",
        "tvdb.api_key": "k",
        "tvdb.pin": "p",
    });
    let groups = json!({"tmdb.rate_limit": {"calls": "120/m", "at_once": 20}});
    let answer = call(
        &app,
        "settings_save",
        json!({"secrets": secrets, "values": groups}),
    )
    .await;
    assert_eq!(answer["errors"], json!([]), "{answer}");
    for (key, value) in live {
        let mut input = json!({"values": {key: value}});
        if key.starts_with("compare.") {
            // Another address needs its Secrets again.
            input["secrets"] =
                json!({"compare.sonarr.api_key": "x", "compare.radarr.api_key": "x"});
        }
        let answer = call(&app, "settings_save", input).await;
        assert_eq!(answer["errors"], json!([]), "{key}: {answer}");
        assert_eq!(answer["restarting"], false, "{key}");
        assert!(serve.borrow().is_none(), "{key}");
        let view = call(&app, "settings_get", json!({})).await;
        let pointer = format!("/values/{}", key.replace('.', "/"));
        assert_eq!(view.pointer(&pointer), Some(&value), "{key}");
    }
}

/// Each group whose type has no default but has a value in force, as a TMDB Rate limit.
fn groups_without_a_default<'a>(
    fields: &'a [bowerbird_settings::Field],
    values: &Value,
    out: &mut Vec<&'a bowerbird_settings::Field>,
) {
    for field in fields {
        let pointer = format!("/{}", field.key.replace('.', "/"));
        let in_force = values.pointer(&pointer).is_some_and(Value::is_object);
        if in_force && field.fields.iter().any(|child| child.required) {
            out.push(field);
        }
        groups_without_a_default(&field.fields, values, out);
    }
}

/// The Settings page saves each changed key alone (#1375).
#[tokio::test]
async fn one_key_of_a_group_without_a_default_saves_on_a_fresh_instance() {
    let dir = tempfile::tempdir().expect("temp dir");
    let view = start(dir.path()).saved.view().expect("view");
    let values = Value::Object(view.values.clone());
    let mut groups = Vec::new();
    groups_without_a_default(&view.fields, &values, &mut groups);
    assert!(!groups.is_empty(), "the schema has such groups");
    for group in groups {
        let pointer = format!("/{}", group.key.replace('.', "/"));
        let whole = values.pointer(&pointer).expect("in force");
        for child in group.fields.iter().filter(|child| child.pinned.is_none()) {
            let Some(value) = values.pointer(&format!("/{}", child.key.replace('.', "/"))) else {
                continue;
            };
            let dir = tempfile::tempdir().expect("temp dir");
            let app = start(dir.path());
            let key = &child.key;
            let answer = call(&app, "settings_save", json!({"values": {key: value}})).await;
            assert_eq!(answer["errors"], json!([]), "{key}: {answer}");
            let view = call(&app, "settings_get", json!({})).await;
            let saved = view.pointer(&format!("/values{pointer}"));
            assert_eq!(saved, Some(whole), "{key}");
        }
    }
}

/// A stand-in qBittorrent 5.2: signs in only with [`STAND_IN_PASSWORD`] (else 401), counts
/// logins, records each list's category, and holds a list open while `held` is set until
/// `release` fires.
#[derive(Default)]
pub(crate) struct StandIn {
    logins: AtomicUsize,
    categories: Mutex<Vec<String>>,
    held: AtomicBool,
    entered: Notify,
    release: Notify,
}

pub(crate) const STAND_IN_PASSWORD: &str = "hunter2";

pub(crate) async fn stand_in() -> (Arc<StandIn>, String) {
    let state = Arc::new(StandIn::default());
    let router =
        axum::Router::new()
            .route(
                "/api/v2/auth/login",
                post(
                    |State(s): State<Arc<StandIn>>,
                     Form(form): Form<HashMap<String, String>>| async move {
                        if form.get("password").map(String::as_str) != Some(STAND_IN_PASSWORD) {
                            return StatusCode::UNAUTHORIZED.into_response();
                        }
                        s.logins.fetch_add(1, Ordering::SeqCst);
                        ([(header::SET_COOKIE, "SID=1; path=/")], "Ok.").into_response()
                    },
                ),
            )
            .route(
                "/api/v2/torrents/info",
                get(
                    |State(s): State<Arc<StandIn>>,
                     Query(query): Query<HashMap<String, String>>| async move {
                        let category = query.get("category").cloned().unwrap_or_default();
                        s.categories.lock().expect("lock").push(category);
                        if s.held.load(Ordering::SeqCst) {
                            s.entered.notify_one();
                            s.release.notified().await;
                        }
                        "[]"
                    },
                ),
            )
            .with_state(Arc::clone(&state));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let url = format!("http://{}/", listener.local_addr().expect("address"));
    tokio::spawn(async move { axum::serve(listener, router).await });
    (state, url)
}

fn categories(server: &StandIn) -> Vec<String> {
    server.categories.lock().expect("lock").clone()
}

/// The download client follows `qbittorrent.*` as saved: the next call takes the new value, a
/// call already on the old server finishes there, and nothing restarts.
#[tokio::test]
async fn the_download_client_follows_its_saved_settings() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path());
    let serve = app.saved.restart();
    let (a, a_url) = stand_in().await;
    let (b, b_url) = stand_in().await;
    let save = |values: Value| {
        let app = &app;
        async move {
            let answer = call(app, "settings_save", values).await;
            assert_eq!(answer["errors"], json!([]), "{answer}");
            assert_eq!(answer["restarting"], false, "{answer}");
        }
    };
    let list = || call(&app, "download_list", json!({}));

    assert_eq!(list().await["client"], "off");
    save(json!({
        "values": {"qbittorrent.url": a_url, "qbittorrent.username": "admin", "qbittorrent.password": "qbittorrent.password"},
        "secrets": {"qbittorrent.password": STAND_IN_PASSWORD},
    }))
    .await;
    assert_eq!(list().await["client"], "ready");
    assert_eq!(a.logins.load(Ordering::SeqCst), 1);

    // A list held open on A when B is saved finishes on A; the next goes to B and logs in.
    a.held.store(true, Ordering::SeqCst);
    let (held, ()) = tokio::join!(list(), async {
        a.entered.notified().await;
        save(json!({
            "values": {"qbittorrent.url": b_url},
            "secrets": {"qbittorrent.password": STAND_IN_PASSWORD},
        }))
        .await;
        a.release.notify_one();
    });
    assert_eq!(held["client"], "ready", "{held}");
    assert_eq!(categories(&a).len(), 2);
    assert!(categories(&b).is_empty());
    assert_eq!(list().await["client"], "ready");
    assert_eq!(b.logins.load(Ordering::SeqCst), 1);
    assert_eq!(categories(&b), ["bowerbird"]);

    save(json!({"values": {"qbittorrent.category": "films"}})).await;
    list().await;
    assert_eq!(categories(&b), ["bowerbird", "films"]);

    // Emptied: no client, as at a start without one, and the round says so once Onboarding
    // has ended (BEHAVIORS.md 8.12).
    let media = dir.path().join("media");
    std::fs::create_dir_all(&media).expect("media");
    crate::onboarding_steps::save_media_paths(&app.registry, &[("media", &media)]).await;
    save(json!({"reset": ["qbittorrent.url"]})).await;
    assert_eq!(list().await["client"], "off");
    app.engine.tick().await.expect("round");
    let warnings = call(&app, "warning_list", json!({})).await;
    let kinds: Vec<&Value> = (warnings["items"].as_array().expect("items").iter())
        .map(|warning| &warning["kind"])
        .collect();
    assert_eq!(kinds, [&json!("client_unavailable")], "{warnings}");
    assert!(serve.borrow().is_none());
}

/// Each `(name, value)` sealed into `dir`'s Secrets folder, as `bowerbird secret set` does.
fn sealed_before(dir: &Path, values: &[(&str, &str)]) {
    let folders = crate::folders::Folders::under(dir);
    let secrets =
        bowerbird_secrets::Secrets::open(&folders.key, &folders.secrets).expect("secrets");
    for (name, value) in values {
        let name = bowerbird_secrets::SecretName::try_new(*name).expect("a name");
        let value = bowerbird_secrets::Plaintext::new((*value).to_owned());
        secrets.set_blocking(&name, &value).expect("sealed");
    }
}

/// A deleted Tracker's own Secrets go with it and are named. One another item names stays, and
/// so does one that is not its own, which only a hand edit can name.
#[tokio::test]
async fn a_deleted_tracker_takes_the_secrets_only_it_used() {
    let dir = tempfile::tempdir().expect("temp dir");
    sealed_before(
        dir.path(),
        &[
            ("tracker.a.username", "u"),
            ("tracker.a.password", "p"),
            ("tracker.b.username", "u"),
        ],
    );
    for (id, username, password) in [
        ("a", "tracker.a.username", "tracker.a.password"),
        ("b", "tracker.b.username", "tracker.a.password"),
        ("c", "auth.session_signing_key", "tracker.b.username"),
    ] {
        let text = format!(
            "adapter: example-form\nurl: http://127.0.0.1:1/\nusername: {username}\npassword: {password}\n"
        );
        hand_written(dir.path(), "trackers", id, &text);
    }
    let app = start(dir.path());
    let delete = async |id: &str| {
        let gone = json!({"config": [{"kind": "tracker", "id": id, "item": null}]});
        let answer = call(&app, "settings_save", gone).await;
        assert_eq!(answer["errors"], json!([]), "{answer}");
        let listed = call(&app, "secret_list", json!({})).await;
        let left: Vec<String> = (listed["secrets"].as_array().expect("secrets").iter())
            .filter_map(|secret| secret["name"].as_str().map(str::to_owned))
            .collect();
        (answer["secrets_removed"].clone(), left)
    };

    let (removed, left) = delete("a").await;
    assert_eq!(removed, json!(["tracker.a.username"]));
    let kept = [
        "auth.session_signing_key",
        "tracker.a.password",
        "tracker.b.username",
    ];
    assert_eq!(left, kept);
    let (removed, left) = delete("c").await;
    assert_eq!(
        (removed, left),
        (Value::Null, kept.map(str::to_owned).to_vec())
    );
    let (removed, left) = delete("b").await;
    assert_eq!(removed, json!(["tracker.b.username"]));
    assert_eq!(left, ["auth.session_signing_key", "tracker.a.password"]);
}

/// A plan answers what its save then does, and writes nothing.
#[tokio::test]
async fn a_plan_lists_what_its_save_changes_and_deletes() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path());
    let (tracker, secrets) = form_tracker();
    let edited = |field: &str, value: Value| {
        let mut tracker = tracker.clone();
        tracker["item"][field] = value;
        json!([tracker])
    };
    let gone = json!([{"kind": "tracker", "id": "ok", "item": null}]);
    let wrote = |action: &str, values: Value| {
        let mut item = json!({"kind": "tracker", "id": "ok", "action": action});
        if values != json!([]) {
            item["values"] = values;
        }
        json!([item])
    };
    let points = json!({"key": "show_points", "from": null, "to": 200});
    let password = json!({"key": "password", "from": null, "to": null, "secret": true});
    let url = json!({"key": "compare.sonarr.url", "from": null, "to": "http://127.0.0.1:1"});
    let key = json!({"key": "compare.sonarr.api_key", "from": null, "to": null, "secret": true});
    let connection = json!({
        "compare.sonarr.url": "http://127.0.0.1:1",
        "compare.sonarr.api_key": "compare.sonarr.api_key",
    });
    let steps = [
        (
            "a new Tracker",
            json!({"config": [tracker], "secrets": secrets}),
            json!({
                "config": wrote("create", json!([])),
                "secrets": ["tracker.ok.password", "tracker.ok.username"],
            }),
        ),
        (
            "one field",
            json!({"config": edited("show_points", json!(200))}),
            json!({"config": wrote("update", json!([points]))}),
        ),
        (
            "the same again",
            json!({"config": edited("show_points", json!(200))}),
            json!({"change": null}),
        ),
        (
            "a Secret under another name",
            json!({
                "config": [{"kind": "tracker", "id": "ok", "item": {
                    "adapter": "example-form", "url": "http://127.0.0.1:1/", "show_points": 200,
                    "username": "tracker.ok.username", "password": "tracker.ok.other",
                }}],
                "secrets": {"tracker.ok.other": "hunter2"},
            }),
            json!({
                "config": wrote("update", json!([password])),
                "secrets": ["tracker.ok.other"],
                "secrets_removed": ["tracker.ok.password"],
            }),
        ),
        (
            "a connection",
            json!({"values": connection, "secrets": {"compare.sonarr.api_key": "hunter2"}}),
            json!({
                "settings": ["compare.sonarr.api_key", "compare.sonarr.url"],
                "values": [key, url],
                "secrets": ["compare.sonarr.api_key"],
            }),
        ),
        (
            "both gone",
            json!({"config": gone, "reset": ["compare.sonarr"]}),
            json!({
                "config": wrote("delete", json!([])),
                "settings": ["compare.sonarr"],
                "secrets_removed": [
                    "compare.sonarr.api_key", "tracker.ok.other", "tracker.ok.username",
                ],
            }),
        ),
    ];
    let stored = async || {
        let config = call(&app, "config_list", json!({"kind": "tracker"})).await;
        let settings = call(&app, "settings_get", json!({})).await;
        let secrets = call(&app, "secret_list", json!({})).await;
        let names: Vec<Value> = (secrets["secrets"].as_array().expect("secrets").iter())
            .map(|secret| secret["name"].clone())
            .collect();
        (config, settings["values"].clone(), names)
    };
    for (step, input, expected) in steps {
        let mut plan = input.clone();
        plan["plan"] = json!(true);
        let before = stored().await;
        let planned = call(&app, "settings_save", plan).await;
        assert_eq!(stored().await, before, "{step}: the plan wrote");
        assert_eq!(planned["errors"], json!([]), "{step}: {planned}");
        assert!(!planned.to_string().contains("hunter2"), "{step}");
        for (field, value) in expected.as_object().expect("fields") {
            assert_eq!(planned[field], *value, "{step}: {field} in {planned}");
        }
        let expects_removal = expected.get("secrets_removed").is_some();
        let removes = planned["secrets_removed"] != Value::Null;
        assert_eq!(removes, expects_removal, "{step}: {planned}");
        let saved = call(&app, "settings_save", input).await;
        for field in [
            "config",
            "settings",
            "values",
            "secrets",
            "secrets_removed",
            "change",
        ] {
            assert_eq!(planned[field], saved[field], "{step}: {field}");
        }
    }
}

/// A Secret's value a hand edit put where its name goes, or under a misspelled key, stays
/// hidden in what replaces it.
#[tokio::test]
async fn a_plan_hides_a_secret_value_typed_into_the_file() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path());
    let text = "adapter: example-form\nurl: http://127.0.0.1:1/\nusername: Hunter 2!\npasword: Hunter 2!\n";
    hand_written(dir.path(), "trackers", "ok", text);
    let (tracker, secrets) = form_tracker();
    let input = json!({"config": [tracker], "secrets": secrets, "plan": true});
    let planned = call(&app, "settings_save", input).await;
    assert_eq!(planned["errors"], json!([]), "{planned}");
    let keys: Vec<&Value> = (planned["config"][0]["values"]
        .as_array()
        .expect("values")
        .iter())
    .map(|value| &value["key"])
    .collect();
    assert_eq!(keys, ["password", "pasword", "username"], "{planned}");
    assert!(!planned.to_string().contains("Hunter"), "{planned}");
}

/// #1852: a new Tracker saved with its access left empty takes the Secrets already set under
/// its own names, and is ready with them.
#[tokio::test]
async fn a_new_tracker_takes_the_secrets_set_under_its_own_names() {
    let dir = tempfile::tempdir().expect("temp dir");
    sealed_before(
        dir.path(),
        &[("tracker.x.username", "u"), ("tracker.x.password", "p")],
    );
    let app = start(dir.path());
    let tracker = json!({"kind": "tracker", "id": "x", "item": {
        "adapter": "example-form",
        "url": "http://127.0.0.1:1/", "username": "", "password": null,
    }});
    let answer = call(&app, "settings_save", json!({"config": [tracker]})).await;
    assert_eq!(answer["errors"], json!([]), "{answer}");
    let listed = call(&app, "config_list", json!({"kind": "tracker"})).await;
    let item = &listed["kinds"][0]["items"][0]["item"];
    assert_eq!(item["username"], "tracker.x.username", "{listed}");
    assert_eq!(item["password"], "tracker.x.password", "{listed}");
    let trackers = call(&app, "tracker_list", json!({})).await;
    assert_eq!(trackers["trackers"][0]["id"], "x", "{trackers}");
    assert_eq!(trackers["trackers"][0]["standing"], "none", "{trackers}");
}

/// #1852: a setting holding no Secret's name takes the one set under its key, so the page,
/// settings_get and secret_list agree. Remove writes null, which takes none, and the same
/// save deletes the Secret.
#[tokio::test]
async fn a_setting_takes_the_secret_set_under_its_key_until_removed() {
    let dir = tempfile::tempdir().expect("temp dir");
    sealed_before(dir.path(), &[("tmdb.api_key", "k")]);
    let app = start(dir.path());
    let view = call(&app, "settings_get", json!({})).await;
    assert_eq!(view["values"]["tmdb"]["api_key"], "tmdb.api_key", "{view}");
    let listed = call(&app, "secret_list", json!({})).await;
    let tmdb = (listed["secrets"].as_array().expect("secrets").iter())
        .find(|secret| secret["name"] == "tmdb.api_key")
        .expect("listed");
    assert_eq!(
        tmdb["used_by"],
        json!([{"by": "settings", "field": "tmdb.api_key"}]),
        "{listed}"
    );

    let removed = json!({"tmdb.api_key": null});
    let answer = call(&app, "settings_save", json!({ "values": removed })).await;
    assert_eq!(answer["errors"], json!([]), "{answer}");
    assert_eq!(answer["secrets_removed"], json!(["tmdb.api_key"]));
    let view = call(&app, "settings_get", json!({})).await;
    assert_eq!(view["values"]["tmdb"]["api_key"], Value::Null, "{view}");
    let listed = call(&app, "secret_list", json!({})).await;
    assert!(!listed.to_string().contains("tmdb.api_key"), "{listed}");
}

/// #3284: a Compare connection's key goes in the save that removes the connection, and a
/// refused save deletes nothing.
#[tokio::test]
async fn a_removed_connection_takes_its_key_with_it() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path());
    let added = json!({
        "values": {
            "compare.sonarr.url": "http://127.0.0.1:1",
            "compare.sonarr.api_key": "compare.sonarr.api_key",
        },
        "secrets": {"compare.sonarr.api_key": "k"},
    });
    let answer = call(&app, "settings_save", added).await;
    assert_eq!(answer["errors"], json!([]), "{answer}");
    assert_eq!(answer["secrets_removed"], Value::Null, "{answer}");

    let refused = json!({"reset": ["compare.sonarr", "no.such"]});
    let answer = call(&app, "settings_save", refused).await;
    assert_ne!(answer["errors"], json!([]), "{answer}");
    let listed = call(&app, "secret_list", json!({})).await;
    assert!(listed.to_string().contains("compare.sonarr.api_key"));

    let answer = call(&app, "settings_save", json!({"reset": ["compare.sonarr"]})).await;
    assert_eq!(answer["secrets_removed"], json!(["compare.sonarr.api_key"]));
}

/// #2934: a page that never saw a typed value saves the Secret's name with no secrets: the
/// stored Secret stays set and in use.
#[tokio::test]
async fn a_save_with_the_unchanged_form_of_a_secret_keeps_it() {
    let dir = tempfile::tempdir().expect("temp dir");
    sealed_before(dir.path(), &[("tmdb.api_key", "k")]);
    let app = start(dir.path());
    let unchanged = json!({"tmdb.api_key": "tmdb.api_key"});
    let answer = call(&app, "settings_save", json!({ "values": unchanged })).await;
    assert_eq!(answer["errors"], json!([]), "{answer}");
    let listed = call(&app, "secret_list", json!({})).await;
    let tmdb = (listed["secrets"].as_array().expect("secrets").iter())
        .find(|secret| secret["name"] == "tmdb.api_key")
        .expect("listed");
    assert_eq!(tmdb["set"], true, "{listed}");
    assert_eq!(
        tmdb["used_by"].as_array().map(Vec::len),
        Some(1),
        "{listed}"
    );
}

/// #2396: the save that removes an added Adapter removes its kept fixtures, so one saved later
/// under the same id starts with none. A changed Adapter keeps them.
#[tokio::test]
async fn a_removed_adapter_takes_its_fixtures_and_one_saved_again_has_none() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path());
    let save = async |item: Value| {
        let config = json!([{"kind": "adapter", "id": "example", "item": item}]);
        let answer = call(&app, "settings_save", json!({ "config": config })).await;
        assert_eq!(answer["errors"], json!([]), "{answer}");
    };
    let fixtures = async || {
        let listed = call(&app, "adapter_fixture_list", json!({"adapter": "example"})).await;
        listed["fixtures"].clone()
    };

    save(adapter("Example")).await;
    let response = json!({
        "status": 200, "url": "https://tracker.example/rss", "headers": {},
        "body": "<rss></rss>", "state": null,
    });
    let from = json!({"response": {"function": "feed_request", "response": response}});
    let keep = json!({"adapter": "example", "name": "empty-feed", "from": from});
    let kept = call(&app, "adapter_fixture_keep", keep).await;
    assert_eq!(kept["change"], "kept", "{kept}");
    save(adapter("Example changed")).await;
    assert_eq!(fixtures().await[0]["name"], "empty-feed");

    save(Value::Null).await;
    save(adapter("Example again")).await;
    assert_eq!(fixtures().await, json!([]));
}

/// #2943: a user name or a password alone is refused on the empty one; both empty is a client
/// with no sign-in.
#[tokio::test]
async fn a_user_name_without_a_password_or_the_reverse_is_refused_on_the_empty_field() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path());
    let refused = |values: Value, secrets: Value| {
        let app = &app;
        async move {
            let answer = call(
                app,
                "settings_save",
                json!({"values": values, "secrets": secrets}),
            )
            .await;
            (answer["errors"][0]["field"].clone(), answer)
        }
    };
    let (field, answer) = refused(json!({"qbittorrent.username": "admin"}), json!({})).await;
    assert_eq!(field, "qbittorrent.password", "{answer}");
    let (field, answer) = refused(
        json!({"qbittorrent.password": "qbittorrent.password"}),
        json!({"qbittorrent.password": "made-up"}),
    )
    .await;
    assert_eq!(field, "qbittorrent.username", "{answer}");
    let (field, answer) = refused(
        json!({"qbittorrent.username": "", "qbittorrent.password": null}),
        json!({}),
    )
    .await;
    assert_eq!(field, Value::Null, "{answer}");
}

/// A Tracker the running process leaves out as Invalid is still switched on by its file.
#[tokio::test]
async fn an_invalid_tracker_counts_as_on_unless_its_file_says_off() {
    for (on, cause) in [("", "none_working"), ("on: false\n", "none_on")] {
        let dir = tempfile::tempdir().expect("temp dir");
        let folder = dir.path().join("films");
        std::fs::create_dir_all(&folder).expect("folder");
        let config = dir.path().join("state/config");
        for kind in ["library", "trackers"] {
            std::fs::create_dir_all(config.join(kind)).expect("config folder");
        }
        let library = format!(
            "media_paths:\n  - id: films\n    path: {}\n",
            folder.display()
        );
        std::fs::write(config.join("library/library.yaml"), library).expect("library.yaml");
        let tracker = format!("adapter: no-such-adapter\n{on}");
        std::fs::write(config.join("trackers/harbor.yaml"), tracker).expect("harbor.yaml");
        let app = start(dir.path());

        let info = call(&app, "system_info", json!({})).await;
        let errors = info["hard_errors"].as_array().expect("hard errors");
        let trackers = errors.iter().find(|e| e["kind"] == "trackers");
        assert_eq!(
            trackers.map(|e| &e["trackers"]),
            Some(&json!(cause)),
            "{info}"
        );
    }
}

/// Starts on `files`, each a path under the config folder and its text.
fn start_on_files(dir: &Path, files: &[(&str, &str)]) -> crate::App {
    for (file, text) in files {
        let path = dir.join("state/config").join(file);
        std::fs::create_dir_all(path.parent().expect("a folder")).expect("config folder");
        std::fs::write(path, text).expect("config file");
    }
    start(dir)
}

/// The Hard errors: an Invalid Config item by its path, any other by its kind.
async fn hard_errors(app: &crate::App) -> Vec<String> {
    let info = call(app, "system_info", json!({})).await;
    let errors = info["hard_errors"].as_array().expect("hard errors");
    let named = errors.iter().map(|e| {
        let file = e["config_item"]["file"].as_str();
        file.or(e["kind"].as_str()).expect("a kind").to_owned()
    });
    named.collect()
}

/// #3177: it read as a Library with no Media path, so Onboarding as unfinished, which hid
/// every line.
#[tokio::test]
async fn a_library_that_does_not_load_is_a_hard_error_beside_the_others() {
    for text in ["media_paths: 5\n", "media_paths: [\n"] {
        let dir = tempfile::tempdir().expect("temp dir");
        let app = start_on_files(dir.path(), &[("library/library.yaml", text)]);
        app.engine.check_client_configured().await;

        assert_eq!(
            hard_errors(&app).await,
            ["library/library.yaml", "download_client", "trackers"],
            "{text}"
        );
        let info = call(&app, "system_info", json!({})).await;
        let file = &info["hard_errors"][0]["config_item"];
        assert_eq!(file["kind"], "library", "{file}");
        assert_ne!(file["errors"][0]["message"], json!(null), "{file}");
        let onboarding = call(&app, "onboarding_get", json!({})).await;
        assert_eq!(onboarding["unfinished"], false, "{onboarding}");
    }
}

#[tokio::test]
async fn a_config_file_of_any_kind_that_does_not_load_is_a_hard_error() {
    for file in [
        "adapters/harbor.yaml",
        "jellyfin_sinks/harbor.yaml",
        "plex_servers/harbor.yaml",
        "profiles/harbor.yaml",
        "trackers/harbor.yaml",
    ] {
        let dir = tempfile::tempdir().expect("temp dir");
        // Shown while Onboarding is unfinished too: somebody wrote the file.
        let app = start_on_files(dir.path(), &[(file, "[\n")]);
        assert_eq!(hard_errors(&app).await, [file]);
    }
}

#[tokio::test]
async fn a_tracker_switched_off_or_with_no_key_yet_is_no_hard_error() {
    let off = "adapter: no-such-adapter\non: false\n";
    let no_key = "adapter: example-form\nurl: http://127.0.0.1:1/\nusername: tracker.lantern.username\npassword: tracker.lantern.password\n";
    let dir = tempfile::tempdir().expect("temp dir");
    let files = [
        ("trackers/harbor.yaml", off),
        ("trackers/lantern.yaml", no_key),
    ];
    let app = start_on_files(dir.path(), &files);
    let listed = call(&app, "config_list", json!({"kind": "tracker"})).await;
    for item in listed["kinds"][0]["items"].as_array().expect("items") {
        assert_ne!(item["errors"], json!([]), "{item}");
    }
    assert_eq!(hard_errors(&app).await, Vec::<String>::new());
}

/// BEHAVIORS 9.7: a save that points an address elsewhere does not take the stored Secret
/// along, nor does naming that Secret at another address.
#[tokio::test]
async fn a_moved_address_needs_its_secret_again() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path());
    let user = bowerbird_core::id::UserId::generate();
    let token = Caller::Token {
        user: user.clone(),
        token: bowerbird_core::id::TokenId::generate(),
    };
    let person = Caller::User(user);
    let save = async |caller: &Caller, input: Value| -> Vec<String> {
        let context = CallContext {
            caller: caller.clone(),
        };
        let answer =
            (app.registry.call(context, "settings_save", input).await).expect("operation answers");
        (answer["errors"].as_array().expect("errors").iter())
            .map(|error| {
                let message = error["message"].as_str().expect("message");
                assert!(message.starts_with("the address changed"), "{error}");
                error["field"].as_str().expect("field").to_owned()
            })
            .collect()
    };
    let sink = |url: &str| {
        json!([{"kind": "jellyfin_sink", "id": "j",
            "item": {"url": url, "api_key": "jellyfin_sink.j.api_key"}}])
    };
    let first = json!({
        "values": {
            "qbittorrent.url": "http://127.0.0.1:1/", "qbittorrent.username": "admin",
            "qbittorrent.password": "qbittorrent.password",
            "compare.sonarr.url": "http://127.0.0.1:2/", "compare.sonarr.api_key": "compare.sonarr.api_key",
            "compare.radarr.url": "http://127.0.0.1:3/", "compare.radarr.api_key": "compare.radarr.api_key",
        },
        "config": sink("http://127.0.0.1:4/"),
        "secrets": {"qbittorrent.password": "x", "compare.sonarr.api_key": "x",
            "compare.radarr.api_key": "x", "jellyfin_sink.j.api_key": "x"},
    });
    assert_eq!(save(&person, first).await, [""; 0]);

    let elsewhere = json!({"values": {"qbittorrent.url": "http://127.0.0.1:9/"}});
    let swapped = json!({"values": {"compare.sonarr.api_key": "compare.radarr.api_key"}});
    let moved = json!({"config": sink("http://127.0.0.1:9/")});
    // Left out, the field still takes the stored Secret (BEHAVIORS 9.19).
    let mut unnamed = moved.clone();
    let item = unnamed["config"][0]["item"].as_object_mut().expect("item");
    item.remove("api_key");
    for caller in [&person, &token] {
        assert_eq!(
            save(caller, elsewhere.clone()).await,
            ["qbittorrent.password"]
        );
        assert_eq!(
            save(caller, swapped.clone()).await,
            ["compare.sonarr.api_key"]
        );
        assert_eq!(save(caller, moved.clone()).await, ["api_key"]);
        assert_eq!(save(caller, unnamed.clone()).await, ["api_key"]);
    }
    let path = json!({"values": {"qbittorrent.url": "http://127.0.0.1:1/qbt"}});
    assert_eq!(save(&token, path).await, [""; 0]);

    // Not in two steps either: the deleted item's Secret went with it, and one stored ahead of
    // its item takes an address only from a person.
    let gone = json!({"reset": ["qbittorrent.url"],
        "config": [{"kind": "jellyfin_sink", "id": "j", "item": null}]});
    assert_eq!(save(&token, gone).await, [""; 0]);
    let ahead = json!({"secrets": {"jellyfin_sink.j.api_key": "x"}});
    assert_eq!(save(&person, ahead).await, [""; 0]);
    assert_eq!(
        save(&token, elsewhere.clone()).await,
        ["qbittorrent.password"]
    );
    assert_eq!(save(&token, moved.clone()).await, ["api_key"]);
    assert_eq!(save(&person, moved).await, [""; 0]);

    let mut given = elsewhere;
    given["secrets"] = json!({"qbittorrent.password": "y"});
    assert_eq!(save(&token, given).await, [""; 0]);
}
