//! What an agent reads before calling: every operation says what it needs and answers,
//! and every input field says what it is.

use serde_json::Value;

/// Whether `schema`, the `$defs` it names, or a branch an `Option` wraps it in has a
/// `description`.
fn described(schema: &Value, defs: Option<&Value>) -> bool {
    if schema.get("description").is_some() {
        return true;
    }
    let referenced = schema
        .get("$ref")
        .and_then(Value::as_str)
        .and_then(|reference| reference.rsplit('/').next())
        .and_then(|def| defs.and_then(|defs| defs.get(def)));
    if referenced.is_some_and(|def| def.get("description").is_some()) {
        return true;
    }
    ["anyOf", "oneOf", "allOf"].iter().any(|key| {
        schema
            .get(*key)
            .and_then(Value::as_array)
            .is_some_and(|branches| branches.iter().any(|branch| described(branch, defs)))
    })
}

fn undescribed(schema: &Value) -> Vec<String> {
    let Some(Value::Object(properties)) = schema.get("properties") else {
        return Vec::new();
    };
    let defs = schema.get("$defs");
    properties
        .iter()
        .filter(|(_, property)| !described(property, defs))
        .map(|(name, _)| name.clone())
        .collect()
}

#[test]
fn every_operation_and_input_field_is_described() {
    let (_dir, app) = crate::test_app();
    let mut missing = Vec::new();
    for spec in app.registry.iter() {
        if spec.description.trim().is_empty() {
            missing.push(format!("{}: description", spec.name));
        }
        let input = Value::Object((*spec.input_schema).clone());
        for field in undescribed(&input) {
            missing.push(format!("{}.{field}", spec.name));
        }
    }
    assert!(
        missing.is_empty(),
        "describe these for agents: {missing:#?}"
    );
}

/// Each key in `fields` and under it that the Settings form labels, named after `whose`,
/// with its description.
fn labelled<'a>(whose: &str, fields: &'a [Value], out: &mut Vec<(String, Option<&'a str>)>) {
    for field in fields {
        let key = field["key"].as_str().unwrap_or_default();
        // A list's or map's `item` has no label of its own; its keys do.
        if !key.is_empty() {
            out.push((format!("{whose}: {key}"), field["description"].as_str()));
        }
        if let Some(children) = field["fields"].as_array() {
            labelled(whose, children, out);
        }
        if field["item"].is_object() {
            labelled(whose, std::slice::from_ref(&field["item"]), out);
        }
    }
}

#[tokio::test]
async fn every_key_the_settings_form_shows_is_described() {
    use bowerbird_core::{CallContext, Caller};
    use serde_json::json;

    let dir = tempfile::tempdir().expect("temp dir");
    let folders = crate::Folders::under(dir.path());
    let secrets =
        bowerbird_secrets::Secrets::open(&folders.key, &folders.secrets).expect("Secrets open");
    let settings = bowerbird_settings::Settings::defaults().expect("defaults load");
    let settings = crate::Loaded::new(settings)
        .expect("sections claimed")
        .settings;
    let app = crate::app(settings, &folders, secrets).expect("app builds");
    let call = |name: &'static str| {
        let context = CallContext {
            caller: Caller::User(bowerbird_core::id::UserId::generate()),
        };
        app.registry.call(context, name, json!({}))
    };
    let settings = call("settings_get").await.expect("settings_get answers");
    let config = call("config_schema").await.expect("config_schema answers");
    let mut keys = Vec::new();
    // A section is a heading, not a key: its keys carry the descriptions.
    for section in settings["fields"].as_array().expect("fields") {
        let fields = section["fields"].as_array().expect("a section's fields");
        labelled("settings", fields, &mut keys);
    }
    for (kind, fields) in config["fields"].as_object().expect("fields by kind") {
        labelled(kind, fields.as_array().expect("a kind's fields"), &mut keys);
    }
    assert!(keys.len() > 50, "found the form's keys: {}", keys.len());
    let missing: Vec<&String> = keys
        .iter()
        .filter(|(_, description)| description.is_none_or(|d| d.trim().is_empty()))
        .map(|(key, _)| key)
        .collect();
    assert!(
        missing.is_empty(),
        "a doc comment on each of these fields says what Bowerbird does with it: {missing:#?}"
    );
}
