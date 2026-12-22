//! Invariant 6 at load (#934): a value typed where a Secret's name belongs, in settings.yaml
//! or a Config item file, is never loaded as a name, answered or logged.

use std::path::Path;

use bowerbird_core::{CallContext, Caller};
use serde_json::{Map, Value, json};

use crate::logs::Logs;

/// Made up; each shape a typed secret could take.
const TYPED: [&str; 3] = [
    "0f1e2d3c4b5a69788796a5b4c3d2e1f0",
    "Made Up: pass!",
    "918273645546372819",
];

async fn call(app: &crate::App, name: &str, input: Value) -> Value {
    let context = CallContext {
        caller: Caller::User(bowerbird_core::id::UserId::generate()),
    };
    app.registry
        .call(context, name, input)
        .await
        .expect("operation answers")
}

/// Each Secret field's dotted key in settings_get's Fields, and a value set there.
fn secret_keys(fields: &Value, found: &mut Vec<String>) {
    for field in fields.as_array().into_iter().flatten() {
        let key = field["key"].as_str().unwrap_or_default();
        match (field["shape"].as_str(), field["item"]["shape"].as_str()) {
            (Some("secret"), _) => found.push(key.to_owned()),
            (Some("map"), Some("secret")) => found.push(format!("{key}.x")),
            (Some("group"), _) => secret_keys(&field["fields"], found),
            _ => {}
        }
    }
}

/// `value` at dotted `key`, as JSON, which YAML reads.
fn file_setting(key: &str, value: Value) -> String {
    let nested = key.rsplit('.').fold(value, |inner, segment| {
        Value::Object(Map::from_iter([(segment.to_owned(), inner)]))
    });
    nested.to_string()
}

fn typed(text: &str) -> Value {
    text.parse::<u64>()
        .map_or_else(|_| json!(text), Value::from)
}

fn settings_file(dir: &Path) -> std::path::PathBuf {
    dir.join("state").join(bowerbird_settings::SETTINGS_FILE)
}

/// What every read a page or agent has answers, joined.
async fn answered(app: &crate::App) -> String {
    let mut all = String::new();
    for name in [
        "settings_get",
        "config_list",
        "secret_list",
        "event_list",
        "warning_list",
    ] {
        all.push_str(&call(app, name, json!({})).await.to_string());
    }
    all
}

#[tokio::test]
async fn a_value_in_a_secret_field_of_settings_yaml_is_left_out_at_load() {
    let empty = tempfile::tempdir().expect("temp dir");
    let view = call(&crate::app_in(empty.path()), "settings_get", json!({})).await;
    let mut keys = Vec::new();
    secret_keys(&view["fields"], &mut keys);
    assert!(!keys.is_empty(), "no Secret field in {}", view["fields"]);

    let mut started = 0;
    for key in &keys {
        for value in TYPED {
            let dir = tempfile::tempdir().expect("temp dir");
            crate::folders::Folders::under(dir.path());
            std::fs::write(settings_file(dir.path()), file_setting(key, typed(value)))
                .expect("settings.yaml");
            let logs = Logs::capture();
            let app = match crate::try_app_in(dir.path(), crate::SourceConstants::default()) {
                Ok(app) => app,
                // A required one, as `auth.oidc.client_secret`, holding no Secret's name stops the start.
                Err(error) => {
                    let message = format!("{error:#}");
                    assert!(message.contains(key.as_str()), "{key}: {message}");
                    assert!(!message.contains(value), "{key}: {message}");
                    continue;
                }
            };
            app.secrets_left_out.clone().start().await;
            let logged = logs.finish();
            started += 1;
            let warned = call(&app, "warning_list", json!({})).await;
            let reasons: Vec<&Value> = (warned["items"].as_array().into_iter().flatten())
                .filter(|warning| warning["kind"] == "unknown_key")
                .map(|warning| &warning["reason"])
                .collect();
            assert_eq!(reasons, [&json!(format!("settings.yaml: {key}"))]);
            assert!(
                app.saved.running().not_secret_names.contains_key(key),
                "{key} loaded {value}"
            );
            assert!(logged.contains(key.as_str()), "{key}: {logged}");
            assert!(!logged.contains(value), "{key}: {logged}");
            let all = answered(&app).await;
            assert!(!all.contains(value), "{key}: {all}");

            // A save of anything else writes it out of the file; its Event holds no value.
            let saved = call(
                &app,
                "settings_save",
                json!({"values": {"pruning.keep_jobs": "5d"}}),
            )
            .await;
            assert_eq!(saved["errors"], json!([]), "{key}: {saved}");
            let text = std::fs::read_to_string(settings_file(dir.path())).expect("settings.yaml");
            assert!(!text.contains(value), "{key}: {text}");
            let all = answered(&app).await;
            assert!(!all.contains(value), "{key}: {all}");
        }
    }
    assert!(started > 0, "every one stopped the start");
}

#[tokio::test]
async fn a_secret_name_under_its_section_loads() {
    let dir = tempfile::tempdir().expect("temp dir");
    crate::folders::Folders::under(dir.path());
    std::fs::write(
        settings_file(dir.path()),
        file_setting("tmdb.api_key", json!("tmdb.api_key")),
    )
    .expect("settings.yaml");
    let app = crate::app_in(dir.path());
    assert!(app.saved.running().not_secret_names.is_empty());
    let view = call(&app, "settings_get", json!({})).await;
    assert_eq!(view["values"]["tmdb"]["api_key"], "tmdb.api_key");

    // Outside its section, even a well-formed name is left out.
    std::fs::write(
        settings_file(dir.path()),
        file_setting("tmdb.api_key", json!("qbittorrent.password")),
    )
    .expect("settings.yaml");
    let app = crate::app_in(dir.path());
    let view = call(&app, "settings_get", json!({})).await;
    assert_eq!(view["values"]["tmdb"]["api_key"], Value::Null);
}

#[tokio::test]
async fn a_value_in_a_config_items_secret_field_is_never_answered_or_logged() {
    let dir = tempfile::tempdir().expect("temp dir");
    crate::folders::Folders::under(dir.path());
    let indexers = dir.path().join("state/config/trackers");
    std::fs::create_dir_all(&indexers).expect("indexers folder");
    for value in TYPED {
        let id = format!("i{}", value.len());
        let item = json!({
            "adapter": "example-form",
            "url": "http://127.0.0.1:1/",
            "username": format!("tracker.{id}.username"),
            "password": typed(value),
        });
        std::fs::write(indexers.join(format!("{id}.yaml")), item.to_string()).expect("item");
    }
    let logs = Logs::capture();
    let app = crate::app_in(dir.path());
    let logged = logs.finish();
    let all = answered(&app).await;
    for value in TYPED {
        assert!(!logged.contains(value), "{logged}");
        assert!(!all.contains(value), "{all}");
    }
    let listed = call(&app, "config_list", json!({"kind": "tracker"})).await;
    let fields: Vec<&str> = listed["kinds"][0]["items"]
        .as_array()
        .expect("items")
        .iter()
        .flat_map(|item| item["errors"].as_array().into_iter().flatten())
        .filter_map(|error| error["field"].as_str())
        .collect();
    assert_eq!(
        fields.iter().filter(|f| **f == "password").count(),
        3,
        "{listed}"
    );
}
