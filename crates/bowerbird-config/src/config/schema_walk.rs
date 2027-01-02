//! What every walk of an item beside its kind's JSON Schema shares.

use serde_json::{Map, Value};

/// The schema's `$defs`, which its `$ref`s name.
pub(crate) fn definitions(schema: &Value) -> Map<String, Value> {
    schema
        .get("$defs")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default()
}

/// The definition `schema`'s `$ref` names.
pub(crate) fn ref_name(schema: &Value) -> Option<&str> {
    schema
        .get("$ref")
        .and_then(Value::as_str)
        .and_then(|target| target.rsplit('/').next())
}

/// `schema` with its `$ref`s followed; the bound stops a cycle.
pub(crate) fn resolve<'a>(
    mut schema: &'a Value,
    definitions: &'a Map<String, Value>,
) -> Option<&'a Value> {
    for _ in 0..8 {
        let Some(name) = ref_name(schema) else {
            return Some(schema);
        };
        schema = definitions.get(name)?;
    }
    None
}

pub(crate) fn child_path(at: &str, key: &str) -> String {
    if at.is_empty() {
        key.to_owned()
    } else {
        format!("{at}.{key}")
    }
}
