use serde_json::{Map, Value};

use crate::schema_walk::{child_path, definitions, resolve};

/// A key no field names.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct UnknownKey {
    /// Dotted, list indices included: `levels.1.old_size`.
    pub key: String,
    /// `key` with each list index `*`, so it survives its list item moving: `levels.*.old_size`.
    pub unindexed: String,
}

/// Removes from `value` every key its JSON Schema does not name where the schema allows
/// no others (`additionalProperties: false`, as `deny_unknown_fields` writes), and answers
/// them. A map or free object holds what it likes.
pub(crate) fn strip_unknown(value: &mut Value, schema: &Value) -> Vec<UnknownKey> {
    let definitions = definitions(schema);
    let mut found = Vec::new();
    walk(value, schema, &definitions, "", "", &mut found);
    found.sort();
    found
}

fn walk(
    value: &mut Value,
    schema: &Value,
    definitions: &Map<String, Value>,
    at: &str,
    unindexed: &str,
    found: &mut Vec<UnknownKey>,
) {
    let Some(mut schema) = resolve(schema, definitions) else {
        return;
    };
    // An `Option` is `anyOf` the struct and null. With more than one object to choose
    // from, nothing is removed: deserializing decides.
    for combinator in ["anyOf", "oneOf"] {
        if let Some(branches) = schema.get(combinator).and_then(Value::as_array) {
            let objects: Vec<&Value> = branches
                .iter()
                .filter_map(|branch| resolve(branch, definitions))
                .filter(|branch| {
                    branch.get("properties").is_some()
                        || branch.get("items").is_some()
                        || branch
                            .get("additionalProperties")
                            .is_some_and(Value::is_object)
                })
                .collect();
            match objects[..] {
                [only] => schema = only,
                _ => return,
            }
        }
    }
    match value {
        Value::Object(object) => {
            let properties = schema.get("properties").and_then(Value::as_object);
            let others = schema.get("additionalProperties");
            let closed = properties.is_some() && others == Some(&Value::Bool(false));
            object.retain(|key, inner| {
                let inner_schema = properties
                    .and_then(|p| p.get(key))
                    .or(others.filter(|s| s.is_object()));
                match inner_schema {
                    Some(inner_schema) => {
                        walk(
                            inner,
                            inner_schema,
                            definitions,
                            &child_path(at, key),
                            &child_path(unindexed, key),
                            found,
                        );
                        true
                    }
                    None if closed => {
                        found.push(UnknownKey {
                            key: child_path(at, key),
                            unindexed: child_path(unindexed, key),
                        });
                        false
                    }
                    None => true,
                }
            });
        }
        Value::Array(items) => {
            if let Some(item_schema) = schema.get("items") {
                let unindexed = child_path(unindexed, "*");
                for (index, item) in items.iter_mut().enumerate() {
                    let at = child_path(at, &index.to_string());
                    walk(item, item_schema, definitions, &at, &unindexed, found);
                }
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use schemars::JsonSchema;
    use serde::Deserialize;
    use serde_json::json;

    use super::*;

    #[derive(Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    #[expect(dead_code, reason = "only its schema matters")]
    struct Item {
        url: String,
        /// A doc comment puts the `$ref` beside a description.
        limit: Option<Limit>,
        media_paths: BTreeMap<String, Limit>,
        spare: Option<BTreeMap<String, Limit>>,
        levels: Vec<Limit>,
        arguments: serde_json::Map<String, Value>,
    }

    #[derive(Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    #[expect(dead_code, reason = "only its schema matters")]
    struct Limit {
        per_minute: u32,
    }

    #[test]
    fn removes_each_unknown_key_at_any_depth() {
        let schema = schemars::schema_for!(Item).to_value();
        let mut item = json!({
            "url": "u",
            "gone": 1,
            "limit": {"per_minute": 1, "burst": 2},
            "media_paths": {"films": {"per_minute": 1, "old": true}},
            "spare": {"a": {"per_minute": 1, "old": true}},
            "levels": [{"per_minute": 1}, {"per_minute": 2, "size": 3}],
            "arguments": {"anything": 1},
        });
        let found: Vec<(String, String)> = strip_unknown(&mut item, &schema)
            .into_iter()
            .map(|unknown| (unknown.key, unknown.unindexed))
            .collect();
        let pairs: Vec<(&str, &str)> = found
            .iter()
            .map(|(key, unindexed)| (key.as_str(), unindexed.as_str()))
            .collect();
        assert_eq!(
            pairs,
            [
                ("gone", "gone"),
                ("levels.1.size", "levels.*.size"),
                ("limit.burst", "limit.burst"),
                ("media_paths.films.old", "media_paths.films.old"),
                ("spare.a.old", "spare.a.old"),
            ]
        );
        assert_eq!(
            item,
            json!({
                "url": "u",
                "limit": {"per_minute": 1},
                "media_paths": {"films": {"per_minute": 1}},
                "spare": {"a": {"per_minute": 1}},
                "levels": [{"per_minute": 1}, {"per_minute": 2}],
                "arguments": {"anything": 1},
            })
        );
    }
}
