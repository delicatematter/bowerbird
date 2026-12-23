//! #2317: every form reads in the order a person fills it in.

use serde_json::Value;

/// Each object schema under `schema`, by where it sits, whose `x-order` does not name
/// exactly its properties.
fn unordered(at: &str, schema: &Value, out: &mut Vec<String>) {
    match schema {
        Value::Object(map) => {
            if let Some(Value::Object(properties)) = map.get("properties")
                && properties.len() > 1
            {
                let mut keys: Vec<&str> = properties.keys().map(String::as_str).collect();
                let named: Vec<&str> = map
                    .get("x-order")
                    .and_then(Value::as_array)
                    .map(|names| names.iter().filter_map(Value::as_str).collect())
                    .unwrap_or_default();
                let mut order = named.clone();
                keys.sort_unstable();
                order.sort_unstable();
                if keys != order {
                    out.push(format!("{at}: keys {keys:?}, x-order {named:?}"));
                }
            }
            for (key, child) in map {
                unordered(&format!("{at}/{key}"), child, out);
            }
        }
        Value::Array(items) => {
            for (index, child) in items.iter().enumerate() {
                unordered(&format!("{at}/{index}"), child, out);
            }
        }
        _ => {}
    }
}

async fn answer(app: &crate::App, name: &'static str) -> Value {
    use bowerbird_core::{CallContext, Caller};

    let context = CallContext {
        caller: Caller::User(bowerbird_core::id::UserId::generate()),
    };
    app.registry
        .call(context, name, serde_json::json!({}))
        .await
        .expect("the operation answers")
}

#[tokio::test]
async fn every_form_orders_its_keys() {
    let (_dir, app) = crate::test_app();
    let config = answer(&app, "config_schema").await;
    let mut missing = Vec::new();
    for (kind, schema) in config["kinds"].as_object().expect("schemas by kind") {
        unordered(kind, schema, &mut missing);
    }
    // The root's properties are the sections, each a page of its own, not one form.
    let settings = &app.saved.running().schema;
    for (key, schema) in settings {
        if key != "properties" {
            unordered(&format!("settings/{key}"), schema, &mut missing);
        }
    }
    for (section, schema) in settings
        .get("properties")
        .and_then(Value::as_object)
        .expect("the sections")
    {
        unordered(&format!("settings/{section}"), schema, &mut missing);
    }
    assert!(
        missing.is_empty(),
        "name each type's keys in #[schemars(extend(\"x-order\" = [...]))], in the order a \
         person fills them in: {missing:#?}"
    );
}

/// Switches that stand below a section's first row: each turns one behavior on or off and has no
/// settings of its own, so it is no feature with a section (rule 21).
const LONE_SWITCHES: [&str; 4] = [
    "compare.lock_never_upgraded",
    "matching.",
    "server.metrics",
    "storage.allow_unchecked_files",
];

/// Each on/off setting under `fields` that is not its section's first, by key.
fn switches_below(fields: &Value, out: &mut Vec<String>) {
    for (row, field) in fields.as_array().into_iter().flatten().enumerate() {
        if row > 0 && field["shape"] == "switch" {
            out.extend(field["key"].as_str().map(str::to_owned));
        }
        switches_below(&field["fields"], out);
    }
}

/// docs/design-language.md, rule 21. `design-check` holds the sections a page builds by hand.
#[tokio::test]
async fn a_features_switch_is_its_sections_first_setting() {
    let (_dir, app) = crate::test_app();
    let settings = answer(&app, "settings_get").await;
    let mut below = Vec::new();
    switches_below(&settings["fields"], &mut below);
    let lone = |key: &String| LONE_SWITCHES.iter().any(|lone| key.starts_with(lone));
    for listed in LONE_SWITCHES {
        assert!(below.iter().any(|key| key.starts_with(listed)), "{listed}");
    }
    below.retain(|key| key.ends_with(".enabled") || !lone(key));
    assert!(
        below.is_empty(),
        "put a feature's switch first in its x-order, as <feature>.enabled: {below:?}"
    );
}
