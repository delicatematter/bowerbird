use std::collections::BTreeSet;

use bowerbird_secrets::SecretName;
use schemars::JsonSchema as _;
use serde_json::{Map, Value};

/// Every Secret `value` names, by dotted field, found through its JSON Schema: a field is
/// a Secret's when its schema is a `SecretName`. A string there that is not a valid name
/// is left to deserializing, which refuses it.
pub(crate) fn secret_fields(value: &Value, schema: &Value) -> BTreeSet<(String, SecretName)> {
    let definitions = schema
        .get("$defs")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let mut found = BTreeSet::new();
    walk(value, schema, &definitions, "", &mut found);
    found
}

fn walk(
    value: &Value,
    schema: &Value,
    definitions: &Map<String, Value>,
    at: &str,
    found: &mut BTreeSet<(String, SecretName)>,
) {
    let mut schema = schema;
    // Follows `$ref`s; the bound stops a cycle.
    for _ in 0..8 {
        let Some(name) = schema
            .get("$ref")
            .and_then(Value::as_str)
            .and_then(|target| target.rsplit('/').next())
        else {
            break;
        };
        if name == SecretName::schema_name() {
            if let Some(Ok(secret)) = value.as_str().map(SecretName::try_new) {
                found.insert((at.to_owned(), secret));
            }
            return;
        }
        match definitions.get(name) {
            Some(definition) => schema = definition,
            None => return,
        }
    }
    for combinator in ["anyOf", "oneOf", "allOf"] {
        for branch in schema
            .get(combinator)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            walk(value, branch, definitions, at, found);
        }
    }
    let field = |key: &str| {
        if at.is_empty() {
            key.to_owned()
        } else {
            format!("{at}.{key}")
        }
    };
    match value {
        Value::Object(object) => {
            let properties = schema.get("properties").and_then(Value::as_object);
            let others = schema.get("additionalProperties").filter(|s| s.is_object());
            for (key, inner) in object {
                if let Some(inner_schema) = properties.and_then(|p| p.get(key)).or(others) {
                    walk(inner, inner_schema, definitions, &field(key), found);
                }
            }
        }
        Value::Array(items) => {
            if let Some(item_schema) = schema.get("items") {
                for (index, item) in items.iter().enumerate() {
                    walk(
                        item,
                        item_schema,
                        definitions,
                        &field(&index.to_string()),
                        found,
                    );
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
    #[expect(dead_code, reason = "only its schema matters")]
    struct Item {
        url: String,
        /// A doc comment puts the `$ref` beside a description.
        api_key: Option<SecretName>,
        access: BTreeMap<String, SecretName>,
        sinks: Vec<Sink>,
    }

    #[derive(Deserialize, JsonSchema)]
    #[expect(dead_code, reason = "only its schema matters")]
    struct Sink {
        token: SecretName,
    }

    #[test]
    fn finds_each_secret_by_its_field() {
        let schema = schemars::schema_for!(Item).to_value();
        let item = json!({
            "url": "not.a.secret",
            "api_key": "a",
            "access": {"cookie": "b", "passkey": "c"},
            "sinks": [{"token": "d"}],
        });
        let found: Vec<(String, String)> = secret_fields(&item, &schema)
            .into_iter()
            .map(|(field, name)| (field, name.to_string()))
            .collect();
        let expected = [
            ("access.cookie", "b"),
            ("access.passkey", "c"),
            ("api_key", "a"),
            ("sinks.0.token", "d"),
        ]
        .map(|(field, name)| (field.to_owned(), name.to_owned()));
        assert_eq!(found, expected);
    }
}
