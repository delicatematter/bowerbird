//! `settings_save` through the registry: settings and Config in one call, all or nothing.

use std::path::Path;

use bowerbird_core::{CallContext, Caller};
use serde_json::{Value, json};

fn start(dir: &Path) -> crate::App {
    crate::app_in(dir, &[])
}

/// An Indexer on the built-in `tracker_three` script, and the Secrets it names, to save with it.
fn tracker_three() -> (Value, Value) {
    let access =
        json!({"username": "indexer.ok.access.username", "password": "indexer.ok.access.password"});
    let indexer = json!({"kind": "indexer", "id": "ok", "item": {"script": "tracker_three", "url": "http://127.0.0.1:1/", "access": access}});
    let secrets = json!({"indexer.ok.access.username": "x", "indexer.ok.access.password": "x"});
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
    let bad_indexer = json!({"kind": "indexer", "id": "broken", "item": {"max_pages": 2}});
    let answer = call(
        &app,
        "settings_save",
        json!({"values": {"http.timeout_seconds": 61, "wants.ask_after_days": "soon"}, "config": [bad_indexer]}),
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
        refused.contains(&("", "wants.ask_after_days")),
        "{refused:?}"
    );
    assert!(
        refused.iter().any(|(kind, _)| *kind == "indexer"),
        "{refused:?}"
    );
    let view = call(&app, "settings_get", json!({})).await;
    assert_eq!(
        view["values"]["http"]["timeout_seconds"], 30,
        "nothing saved"
    );

    let (good_indexer, secrets) = tracker_three();
    let answer = call(
        &app,
        "settings_save",
        json!({"values": {"http.timeout_seconds": 61}, "config": [good_indexer], "secrets": secrets}),
    )
    .await;
    assert_eq!(answer["errors"], json!([]), "{answer}");
    assert_eq!(answer["settings"], json!(["http.timeout_seconds"]));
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
    assert_eq!(view["values"]["http"]["timeout_seconds"], 61);
    assert_eq!(view["restarting"], false);

    let answer = call(
        &restarted,
        "settings_save",
        json!({"reset": ["http.timeout_seconds"]}),
    )
    .await;
    assert_eq!(answer["errors"], json!([]), "{answer}");
    let view = call(&restarted, "settings_get", json!({})).await;
    assert_eq!(
        view["values"]["http"]["timeout_seconds"], 30,
        "back to its default"
    );
}

/// #491: a refused value names its key and what the Field takes, never a Rust type.
#[tokio::test]
async fn a_refused_value_says_what_its_field_takes() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path());
    let library = json!({"kind": "library", "id": "library", "item": {
        "media_paths": {"movies": {"path": "/m", "storage": {"filesystem": "fat"}, "holds": "film"}},
        "default_media_path": "movies",
        "max_gone_percent": 300,
    }});
    let answer = call(
        &app,
        "settings_save",
        json!({"values": {"wants.ask_after_days": -5, "http.timeout_seconds": "abc", "engine.place_unchecked": "yes"}, "config": [library]}),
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
            ("engine.place_unchecked", "on or off"),
            ("http.timeout_seconds", "a whole number, at least 0"),
            ("wants.ask_after_days", "a whole number, at least 0"),
            ("max_gone_percent", "a whole number from 0 to 255"),
            (
                "media_paths.movies.storage.filesystem",
                "one of btrfs, xfs, zfs, plain"
            ),
        ],
        "{answer}"
    );
}

/// The UI does not check `default_media_path`; this refusal, by its key, is the only check.
#[tokio::test]
async fn a_default_media_path_naming_no_media_path_is_refused_by_its_key() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path());
    let library = json!({"kind": "library", "id": "library", "item": {
        "media_paths": {"movies": {"path": "/m"}},
        "default_media_path": "gone",
    }});
    let answer = call(&app, "settings_save", json!({ "config": [library] })).await;
    let refused = &answer["errors"];
    assert_eq!(
        refused,
        &json!([{"kind": "library", "id": "library", "field": "default_media_path", "message": "no Media path named gone"}]),
        "{answer}"
    );
    let listed = call(&app, "config_list", json!({"kind": "library"})).await;
    assert_eq!(listed["kinds"][0]["items"], json!([]), "{listed}");
}

/// A setting is read once at start, so `serve` restarts on a save that changes one; the
/// start that follows runs with every saved value.
#[tokio::test]
async fn a_saved_setting_restarts_serve_and_is_in_force_after() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path());
    let serve = app.saved.restart();
    let (indexer, secrets) = tracker_three();
    let answer = call(
        &app,
        "settings_save",
        json!({"config": [indexer], "secrets": secrets}),
    )
    .await;
    assert_eq!(answer["restarting"], false, "Config applies without one");
    assert!(!*serve.borrow());

    let values = json!({
        "downloads.give_up_after_minutes": 90.0,
    });
    let answer = call(&app, "settings_save", json!({ "values": values })).await;
    assert_eq!(answer["errors"], json!([]), "{answer}");
    assert_eq!(answer["restarting"], true);
    assert!(*serve.borrow(), "serve's signal to restart");
    let view = call(&app, "settings_get", json!({})).await;
    assert_eq!(view["restarting"], true);

    drop((serve, app));
    let restarted = start(dir.path());
    let running = call(&restarted, "settings_effective", json!({})).await;
    assert_eq!(
        running["settings"]["downloads"]["give_up_after_minutes"],
        90.0
    );
}

/// An Indexer naming a Secret not yet set is ignored; the Secret set in a later save is in
/// force at once, and no answer carries its value.
#[tokio::test]
async fn a_secret_saved_later_is_in_force_at_once_and_never_echoed() {
    const VALUE: &str = "dummy-k3y-536";
    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path());
    let indexer = json!({"kind": "indexer", "id": "one", "item": {
        "script": "tracker_one",
        "url": "http://127.0.0.1:1/",
        "access": {"api_key": "indexer.one.access.api_key"},
    }});
    let answer = call(&app, "settings_save", json!({"config": [indexer]})).await;
    assert_eq!(answer["errors"], json!([]), "{answer}");
    let listed = call(&app, "config_list", json!({"kind": "indexer"})).await;
    let errors = &listed["kinds"][0]["items"][0]["errors"];
    assert!(errors.to_string().contains("is not set"), "{listed}");

    let secrets = json!({"indexer.one.access.api_key": VALUE});
    let answer = call(&app, "settings_save", json!({ "secrets": secrets })).await;
    assert_eq!(answer["errors"], json!([]), "{answer}");
    let listed = call(&app, "config_list", json!({"kind": "indexer"})).await;
    assert_eq!(
        listed["kinds"][0]["items"][0]["errors"],
        json!([]),
        "{listed}"
    );
    let secrets = call(&app, "secret_list", json!({})).await;
    for text in [answer.to_string(), listed.to_string(), secrets.to_string()] {
        assert!(!text.contains(VALUE), "echoed: {text}");
    }
    let used_by = &secrets["secrets"][0]["used_by"][0];
    assert_eq!(used_by["id"], "one", "{secrets}");
}

/// #552: an Indexer saved without its Secret is not in `indexer_list` (Settings reads it
/// off); once the Secret is saved it is, with no session, refusal or pause (ready).
#[tokio::test]
async fn an_indexer_without_its_secret_is_off_and_with_it_ready() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path());
    let (indexer, secrets) = tracker_three();
    let answer = call(&app, "settings_save", json!({"config": [indexer]})).await;
    assert_eq!(answer["errors"], json!([]), "{answer}");
    let listed = call(&app, "indexer_list", json!({})).await;
    assert_eq!(listed["indexers"], json!([]), "{listed}");

    let answer = call(&app, "settings_save", json!({ "secrets": secrets })).await;
    assert_eq!(answer["errors"], json!([]), "{answer}");
    let listed = call(&app, "indexer_list", json!({})).await;
    let ok = &listed["indexers"][0];
    assert_eq!(ok["id"], "ok", "{listed}");
    assert_eq!(ok["signed_in"], false, "{listed}");
    assert!(
        ok.get("sign_in_hold").is_none() && ok.get("refused_until").is_none(),
        "{listed}"
    );
}

/// #604: `secret_remove` refuses a Secret anything names, naming what; Bowerbird's own
/// without a hint, and `settings_save` refuses to set that one (#751). One nothing names is
/// removed.
#[tokio::test]
async fn a_secret_in_use_is_refused_and_an_unused_one_removed() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path());
    let (indexer, secrets) = tracker_three();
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

    let (kind, message, hint) = refused("session-signing-key").await;
    assert_eq!(kind, bowerbird_core::ErrorKind::Conflict);
    assert_eq!(message, "Secret session-signing-key is used by session");
    assert_eq!(hint, None);
    let answer = call(
        &app,
        "settings_save",
        json!({"secrets": {"session-signing-key": "x"}}),
    )
    .await;
    assert_eq!(
        answer["errors"],
        json!([{"kind": null, "id": null, "field": "session-signing-key", "message": "Secret session-signing-key is used by session"}]),
        "{answer}"
    );
    let (kind, message, hint) = refused("indexer.ok.access.password").await;
    assert_eq!(kind, bowerbird_core::ErrorKind::Conflict);
    assert_eq!(
        message,
        "Secret indexer.ok.access.password is used by indexer ok access.password"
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
            "indexer.ok.access.password",
            "indexer.ok.access.username",
            "session-signing-key"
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

    let values = json!({"values": {"wants.ask_after_days": 9}});
    let answer = call(&app, "settings_save", values).await;
    assert_eq!(answer["errors"], json!([]), "{answer}");
    let view = call(&app, "settings_get", json!({})).await;
    assert_eq!(view["values"]["wants"]["ask_after_days"], 9);

    let profile =
        |item: Value| json!({"config": [{"kind": "profile", "id": "mine", "item": item}]});
    let levels = json!({"levels": [{"resolution": "1080p"}]});
    let answer = call(&app, "settings_save", profile(levels)).await;
    assert_eq!(answer["config"][0]["action"], "create", "{answer}");
    let listed = call(&app, "config_list", json!({"kind": "profile"})).await;
    assert_eq!(listed["kinds"][0]["items"][0]["id"], "mine", "{listed}");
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
