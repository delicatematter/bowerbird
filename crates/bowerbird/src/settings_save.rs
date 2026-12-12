//! `settings_save` through the registry: settings and Config in one call, all or nothing.

use std::path::Path;

use bowerbird_core::{CallContext, Caller};
use bowerbird_settings::Settings;
use serde_json::{Value, json};

fn start(data_dir: &Path) -> crate::App {
    let environment = [(
        "BOWERBIRD_PATHS__DATA_DIR".to_owned(),
        data_dir.display().to_string(),
    )];
    let settings = Settings::from_sources(None, environment, &[]).expect("settings load");
    crate::app(settings).expect("app builds")
}

async fn call(app: &crate::App, name: &str, input: Value) -> Value {
    let context = CallContext {
        caller: Caller::Local,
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
        json!({"values": {"http.timeout_seconds": 61, "wants.default_profile": "nope"}, "config": [bad_indexer]}),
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
        refused.contains(&("", "wants.default_profile")),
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

    let good_indexer =
        json!({"kind": "indexer", "id": "ok", "item": {"url": "http://127.0.0.1:1/"}});
    let answer = call(
        &app,
        "settings_save",
        json!({"values": {"http.timeout_seconds": 61}, "config": [good_indexer]}),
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

/// A setting is read once at start, so `serve` restarts on a save that changes one; the
/// start that follows runs with every saved value.
#[tokio::test]
async fn a_saved_setting_restarts_serve_and_is_in_force_after() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path());
    let serve = app.saved.restart();
    let indexer = json!({"kind": "indexer", "id": "ok", "item": {"url": "http://127.0.0.1:1/"}});
    let answer = call(&app, "settings_save", json!({"config": [indexer]})).await;
    assert_eq!(answer["restarting"], false, "Config applies without one");
    assert!(!*serve.borrow());

    let values = json!({
        "http.indexer_rate_limit": {"per_minute": 7, "burst": 2},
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
    let indexers = call(&restarted, "indexer_list", json!({})).await;
    assert_eq!(
        indexers["indexers"][0]["rate_limit"],
        json!({"per_minute": 7, "burst": 2}),
        "{indexers}"
    );
}
