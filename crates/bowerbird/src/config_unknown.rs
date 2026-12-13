//! #652: every Config kind, as `main` claims it, loads an item whose file has a key this
//! build does not know, and still refuses a known key of the wrong type.

use std::fs;
use std::path::Path;

use bowerbird_core::{CallContext, Caller};
use serde_json::{Value, json};

/// Each kind's folder, a valid item, and a known key with a value of the wrong type.
const ITEMS: [(&str, &str, &str, &str); 7] = [
    (
        "library",
        "library",
        "roots: {films: {path: /media/films}}\ndefault_root: films\n",
        "max_gone_percent: lots\n",
    ),
    (
        "profiles",
        "hd",
        "levels: [{resolution: 1080p}]\n",
        "tolerance_percent: lots\n",
    ),
    (
        "indexer_scripts",
        "tracker_three",
        include_str!("../../bowerbird-indexers/scripts/tracker_three/script.yaml"),
        "hosts: one\n",
    ),
    (
        "indexers",
        "ok",
        "script: tracker_three\nurl: http://127.0.0.1:1/\naccess: {username: a, password: a}\n",
        "max_pages: many\n",
    ),
    (
        "webhooks",
        "hook",
        "operation: want_add\nsecret: a\n",
        "arguments: []\n",
    ),
    (
        "webhook_sinks",
        "sink",
        "url: http://127.0.0.1:1/\nsecret: a\n",
        "attempts: often\n",
    ),
    (
        "jellyfin_sinks",
        "jellyfin",
        "url: http://127.0.0.1:1/\napi_key: a\n",
        "batch_seconds: soon\n",
    ),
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

fn write_all(config: &Path, extra: impl Fn(&str) -> String) {
    for (folder, id, item, wrong) in ITEMS {
        let path = config.join(folder).join(format!("{id}.yaml"));
        fs::create_dir_all(path.parent().expect("a folder")).expect("folder made");
        fs::write(path, format!("{item}{}", extra(wrong))).expect("file written");
    }
}

/// `(folder, id, unknown keys, fields in error)`.
type Listed = (String, String, Vec<String>, Vec<String>);

fn texts(values: &Value, key: Option<&str>) -> Vec<String> {
    values
        .as_array()
        .into_iter()
        .flatten()
        .map(|v| key.map_or(v, |k| &v[k]).as_str().unwrap_or("").to_owned())
        .collect()
}

async fn listed(dir: &Path) -> Vec<Listed> {
    let app = crate::app_in(dir, &[]);
    let kinds = call(&app, "config_list", json!({})).await;
    let mut found = Vec::new();
    for kind in kinds["kinds"].as_array().expect("kinds") {
        for item in kind["items"].as_array().expect("items") {
            found.push((
                kind["folder"].as_str().unwrap_or("").to_owned(),
                item["id"].as_str().unwrap_or("").to_owned(),
                texts(&item["unknown"], None),
                texts(&item["errors"], Some("field")),
            ));
        }
    }
    found.sort();
    found
}

/// Every item with `renamed_key` unknown; with `wrong`, its wrong key in error.
fn expected(wrong: bool) -> Vec<Listed> {
    let mut items: Vec<Listed> = ITEMS
        .iter()
        .map(|(folder, id, _, wrong_key)| {
            let key = wrong_key.split(':').next().unwrap_or("").to_owned();
            (
                (*folder).to_owned(),
                (*id).to_owned(),
                vec!["renamed_key".to_owned()],
                if wrong { vec![key] } else { Vec::new() },
            )
        })
        .collect();
    items.sort();
    items
}

#[tokio::test]
async fn every_kind_loads_with_an_unknown_key_and_refuses_a_wrong_type() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = crate::app_in(dir.path(), &[]);
    for name in ["a", "username", "password"] {
        call(&app, "secret_set", json!({"name": name, "value": "x"})).await;
    }
    drop(app);
    let config = dir.path().join("state/config");
    write_all(&config, |_| "renamed_key: 1\n".to_owned());
    assert_eq!(listed(dir.path()).await, expected(false));
    write_all(&config, |wrong| format!("renamed_key: 1\n{wrong}"));
    assert_eq!(listed(dir.path()).await, expected(true));
}
