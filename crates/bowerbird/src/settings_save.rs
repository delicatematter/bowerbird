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
    let mut settings = Settings::from_sources(None, environment, &[]).expect("settings load");
    settings.read_saved().expect("no saved file yet is fine");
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
    let view = call(&app, "settings_get", json!({})).await;
    assert_eq!(view["restart"], json!(["http.timeout_seconds"]));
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
    assert_eq!(view["restart"], json!([]));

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
