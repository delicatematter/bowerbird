//! What an agent reads before calling: every operation says what it needs and answers,
//! and every input field says what it is.

use bowerbird_settings::Settings;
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
    let app = crate::app(Settings::defaults().expect("defaults load")).expect("app builds");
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
