//! A tool's input schema as `tools/list` carries it: an agent pays for every byte in each
//! session, so what it can read elsewhere, or what says nothing, goes. A call is
//! still checked against the full type, and `GET /api/v1/operations/<name>` serves the
//! schema whole.

use std::collections::{BTreeMap, BTreeSet};

use bowerbird_core::page::Limit;
use serde_json::{Map, Value, json};

const DEFS: &str = "$defs";
const REF: &str = "$ref";
const DEF_PREFIX: &str = "#/$defs/";

/// The description that replaces a `$defs` entry, by its schema name; built by
/// `Config::config_schema_pointers`. A plain lookup, not a vocabulary concept.
pub type ConfigPointers = BTreeMap<String, String>;

pub fn lean(schema: &mut Map<String, Value>, pointers: &ConfigPointers) {
    allow_unknown_keys(schema);
    point_to_config_schema(schema, pointers);
    inline_single_use(schema, pointers);
    drop_null_options(schema, pointers);
    drop_null_defaults(schema);
    drop_empty(schema);
    drop_repeats(schema);
}

/// Descriptions the full schema carries, that say no more than the property's name or its `enum`.
const REPEATS: [&str; 3] = [
    Limit::DESCRIPTION,
    "Its config item's name.",
    "`film` or `show`.",
];

/// Drops the [`REPEATS`], and "A `title_` id." from a property named `title_id`: the server's
/// instructions say how an id is made. An id under any other name keeps its description.
fn drop_repeats(schema: &mut Map<String, Value>) {
    let said = schema.get("description").and_then(Value::as_str);
    if said.is_some_and(|said| REPEATS.contains(&said)) {
        schema.remove("description");
    }
    if let Some(Value::Object(properties)) = schema.get_mut("properties") {
        for (name, property) in properties.iter_mut() {
            let Some(entity) = name.strip_suffix("id") else {
                continue;
            };
            let said = property.get("description").and_then(Value::as_str);
            let repeats = ["A", "An"]
                .iter()
                .any(|article| said == Some(format!("{article} `{entity}` id.").as_str()));
            if repeats && let Value::Object(property) = property {
                property.remove("description");
            }
        }
    }
    for value in schema.values_mut() {
        each_object(value, &mut drop_repeats);
    }
}

/// A default object of nulls only (`ids`) says what leaving the property out does.
fn drop_null_defaults(schema: &mut Map<String, Value>) {
    if let Some(Value::Object(default)) = schema.get("default")
        && !default.is_empty()
        && default.values().all(Value::is_null)
    {
        schema.remove("default");
    }
    for value in schema.values_mut() {
        each_object(value, &mut drop_null_defaults);
    }
}

/// Drops an empty default (`false`, 0, `[]`, `{}`), which an optional property left out is anyway,
/// and a minimum of 0: a number below it is still refused.
fn drop_empty(schema: &mut Map<String, Value>) {
    let empty = match schema.get("default") {
        Some(Value::Bool(on)) => !on,
        Some(Value::Number(number)) => number.as_u64() == Some(0),
        Some(Value::Array(all)) => all.is_empty(),
        Some(Value::Object(all)) => all.is_empty(),
        _ => false,
    };
    if empty {
        schema.remove("default");
    }
    if schema.get("minimum").and_then(Value::as_u64) == Some(0) {
        schema.remove("minimum");
    }
    for value in schema.values_mut() {
        each_object(value, &mut drop_empty);
    }
}

/// Drops every `"additionalProperties": false`: a call with an unknown key is still
/// refused, naming it.
fn allow_unknown_keys(schema: &mut Map<String, Value>) {
    if schema.get("additionalProperties") == Some(&Value::Bool(false)) {
        schema.remove("additionalProperties");
    }
    for value in schema.values_mut() {
        each_object(value, &mut allow_unknown_keys);
    }
}

/// A Config item an input embeds (`indexer_test`'s `tracker`, `profile_check`'s `draft`)
/// is described by `config_schema`, as `settings_save`'s `item` already is.
fn point_to_config_schema(schema: &mut Map<String, Value>, pointers: &ConfigPointers) {
    let Some(Value::Object(defs)) = schema.get_mut(DEFS) else {
        return;
    };
    for (name, def) in defs.iter_mut() {
        if let Some(pointer) = pointers.get(name) {
            *def = json!({"description": pointer});
        }
    }
}

/// A definition referenced once is written where it is used. Drops the definitions
/// [`point_to_config_schema`] left unreachable.
fn inline_single_use(schema: &mut Map<String, Value>, pointers: &ConfigPointers) {
    drop_unreachable_defs(schema);
    let Some(Value::Object(mut defs)) = schema.remove(DEFS) else {
        return;
    };
    let mut uses = BTreeMap::<String, usize>::new();
    let mut root = Value::Object(std::mem::take(schema));
    let all = defs.values().chain([&root]);
    for value in all {
        for name in refs(value) {
            *uses.entry(name).or_default() += 1;
        }
    }
    // Every definition left is reachable from the root, so one used once is not on a
    // cycle and expanding it ends.
    let single: Map<String, Value> = defs
        .iter()
        .filter(|(name, _)| uses.get(*name) == Some(&1))
        .map(|(name, def)| (name.clone(), def.clone()))
        .collect();
    defs.retain(|name, _| !single.contains_key(name));
    expand(&mut root, &single, pointers);
    for def in defs.values_mut() {
        expand(def, &single, pointers);
    }
    if let Value::Object(root) = root {
        *schema = root;
    }
    if !defs.is_empty() {
        schema.insert(DEFS.to_owned(), Value::Object(defs));
    }
}

/// An optional property's `anyOf: [T, {"type": "null"}]` or `type: [T, "null"]` becomes `T`:
/// serde reads null as absent, and leaving the property out already says it is optional. A
/// required one, and one whose description says what null does, keeps its null.
fn drop_null_options(schema: &mut Map<String, Value>, pointers: &ConfigPointers) {
    let required: BTreeSet<String> = match schema.get("required") {
        Some(Value::Array(names)) => names
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
        _ => BTreeSet::new(),
    };
    if let Some(Value::Object(properties)) = schema.get_mut("properties") {
        for (name, property) in properties.iter_mut() {
            if let Value::Object(property) = property
                && !required.contains(name)
            {
                unwrap_null_option(property, pointers);
            }
        }
    }
    for value in schema.values_mut() {
        each_object(value, &mut |object| drop_null_options(object, pointers));
    }
}

fn unwrap_null_option(property: &mut Map<String, Value>, pointers: &ConfigPointers) {
    if let Some(Value::Array(types)) = property.get("type")
        && let [some, null] = types.as_slice()
        && *null == json!("null")
        && !says_what_null_does(property)
    {
        let some = some.clone();
        property.insert("type".to_owned(), some);
        return;
    }
    let Some(Value::Array(any_of)) = property.get("anyOf") else {
        return;
    };
    let [Value::Object(some), null] = any_of.as_slice() else {
        return;
    };
    if *null != json!({"type": "null"}) {
        return;
    }
    let some = some.clone();
    property.remove("anyOf");
    merge(property, some, pointers);
}

fn says_what_null_does(property: &Map<String, Value>) -> bool {
    let description = property.get("description").and_then(Value::as_str);
    description.is_some_and(|text| text.contains("null"))
}

/// `{"$ref": X, ..}` takes X's own keys.
fn expand(value: &mut Value, single: &Map<String, Value>, pointers: &ConfigPointers) {
    match value {
        Value::Object(object) => {
            let name = object
                .get(REF)
                .and_then(Value::as_str)
                .and_then(|reference| reference.strip_prefix(DEF_PREFIX));
            if let Some(Value::Object(def)) = name.and_then(|name| single.get(name)) {
                let mut def = Value::Object(def.clone());
                expand(&mut def, single, pointers);
                object.remove(REF);
                if let Value::Object(def) = def {
                    merge(object, def, pointers);
                }
            } else {
                for child in object.values_mut() {
                    expand(child, single, pointers);
                }
            }
        }
        Value::Array(all) => {
            for child in all {
                expand(child, single, pointers);
            }
        }
        _ => {}
    }
}

/// `into` keeps its own keys and takes the rest. Where both describe it, the use's
/// description stands alone: it says what the field is to this operation, and the
/// type's is in the full schema. A pointer to `config_schema` is joined to it; its text
/// ("config_schema describes kind `x`.") is known by value, as no type's doc reads so.
fn merge(into: &mut Map<String, Value>, from: Map<String, Value>, pointers: &ConfigPointers) {
    for (key, value) in from {
        match (key.as_str(), into.get_mut(&key), value) {
            ("description", Some(Value::String(mine)), Value::String(theirs))
                if pointers.values().any(|pointer| *pointer == theirs) =>
            {
                mine.push(' ');
                mine.push_str(&theirs);
            }
            (_, Some(_), _) => {}
            (_, None, value) => {
                into.insert(key, value);
            }
        }
    }
}

fn drop_unreachable_defs(schema: &mut Map<String, Value>) {
    let Some(Value::Object(defs)) = schema.remove(DEFS) else {
        return;
    };
    let mut reached = BTreeSet::new();
    let mut next: Vec<String> = schema.values().flat_map(refs).collect();
    while let Some(name) = next.pop() {
        if let Some(def) = defs.get(&name)
            && reached.insert(name)
        {
            next.extend(refs(def));
        }
    }
    let defs: Map<String, Value> = defs
        .into_iter()
        .filter(|(name, _)| reached.contains(name))
        .collect();
    if !defs.is_empty() {
        schema.insert(DEFS.to_owned(), Value::Object(defs));
    }
}

/// The definitions `value` references, once per reference.
fn refs(value: &Value) -> Vec<String> {
    match value {
        Value::Object(object) => {
            let own = object
                .get(REF)
                .and_then(Value::as_str)
                .and_then(|reference| reference.strip_prefix(DEF_PREFIX))
                .map(str::to_owned);
            own.into_iter()
                .chain(object.values().flat_map(refs))
                .collect()
        }
        Value::Array(all) => all.iter().flat_map(refs).collect(),
        _ => Vec::new(),
    }
}

fn each_object(value: &mut Value, apply: &mut impl FnMut(&mut Map<String, Value>)) {
    match value {
        Value::Object(object) => apply(object),
        Value::Array(all) => {
            for child in all {
                each_object(child, apply);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leaned(mut schema: Value, pointers: &ConfigPointers) -> Value {
        let Value::Object(object) = &mut schema else {
            panic!("an object");
        };
        lean(object, pointers);
        schema
    }

    #[test]
    fn a_definition_used_once_is_inlined_and_one_used_twice_stays() {
        let schema = json!({
            "type": "object",
            "properties": {
                "scope": {"$ref": "#/$defs/Scope", "description": "What it covers."},
                "a": {"$ref": "#/$defs/Kind"},
                "b": {"$ref": "#/$defs/Kind"},
            },
            "$defs": {
                "Scope": {
                    "description": "Parts of a title.",
                    "type": "object",
                    "properties": {"part": {"$ref": "#/$defs/Part"}},
                },
                "Part": {"type": "integer", "minimum": 1},
                "Kind": {"enum": ["film", "show"]},
                "Unused": {"type": "string"},
            },
        });
        assert_eq!(
            leaned(schema, &ConfigPointers::new()),
            json!({
                "type": "object",
                "properties": {
                    "scope": {
                        "description": "What it covers.",
                        "type": "object",
                        "properties": {"part": {"type": "integer", "minimum": 1}},
                    },
                    "a": {"$ref": "#/$defs/Kind"},
                    "b": {"$ref": "#/$defs/Kind"},
                },
                "$defs": {"Kind": {"enum": ["film", "show"]}},
            })
        );
    }

    #[test]
    fn an_optional_null_goes_and_a_required_one_stays() {
        let schema = json!({
            "type": "object",
            "required": ["must"],
            "properties": {
                "may": {"anyOf": [{"type": "string"}, {"type": "null"}], "description": "Maybe."},
                "must": {"anyOf": [{"type": "string"}, {"type": "null"}]},
                "text": {"type": ["string", "null"]},
                "both": {"type": ["boolean", "null"], "description": "null: both."},
            },
        });
        assert_eq!(
            leaned(schema, &ConfigPointers::new()),
            json!({
                "type": "object",
                "required": ["must"],
                "properties": {
                    "may": {"type": "string", "description": "Maybe."},
                    "must": {"anyOf": [{"type": "string"}, {"type": "null"}]},
                    "text": {"type": "string"},
                    "both": {"type": ["boolean", "null"], "description": "null: both."},
                },
            })
        );
    }

    #[test]
    fn a_default_that_says_nothing_goes_and_any_other_stays() {
        let schema = json!({
            "properties": {
                "ids": {"type": "object", "default": {"tmdb_id": null, "imdb_id": null}},
                "scope": {"type": "object", "default": {"future": true, "specials": null}},
                "values": {"type": "object", "default": {}},
                "names": {"type": "array", "default": []},
                "plan": {"type": "boolean", "default": false},
                "on": {"type": "boolean", "default": true},
                "offset": {"type": "integer", "default": 0, "minimum": 0},
                "limit": {"type": "integer", "default": 100, "minimum": 1},
            },
        });
        assert_eq!(
            leaned(schema, &ConfigPointers::new()),
            json!({
                "properties": {
                    "ids": {"type": "object"},
                    "scope": {"type": "object", "default": {"future": true, "specials": null}},
                    "values": {"type": "object"},
                    "names": {"type": "array"},
                    "plan": {"type": "boolean"},
                    "on": {"type": "boolean", "default": true},
                    "offset": {"type": "integer"},
                    "limit": {"type": "integer", "default": 100, "minimum": 1},
                },
            })
        );
    }

    #[test]
    fn a_description_that_repeats_the_name_goes_and_any_other_stays() {
        let schema = json!({
            "properties": {
                "title_id": {"type": "string", "description": "A `title_` id."},
                "after_id": {"type": "string", "description": "An `event_` id."},
                "want_id": {"type": "string", "description": "Instead of `title_id`."},
                "limit": {"type": "integer", "description": Limit::DESCRIPTION},
                "length": {"type": "integer", "description": "At most this many."},
            },
        });
        assert_eq!(
            leaned(schema, &ConfigPointers::new()),
            json!({
                "properties": {
                    "title_id": {"type": "string"},
                    "after_id": {"type": "string", "description": "An `event_` id."},
                    "want_id": {"type": "string", "description": "Instead of `title_id`."},
                    "limit": {"type": "integer"},
                    "length": {"type": "integer", "description": "At most this many."},
                },
            })
        );
    }

    #[test]
    fn a_config_item_points_to_config_schema() {
        let schema = json!({
            "type": "object",
            "additionalProperties": false,
            "properties": {
                "draft": {"anyOf": [{"$ref": "#/$defs/Profile"}, {"type": "null"}]},
                "saved": {
                    "anyOf": [{"$ref": "#/$defs/Saved"}, {"type": "null"}],
                    "description": "One to try.",
                },
            },
            "$defs": {
                "Profile": {"type": "object", "properties": {"level": {"$ref": "#/$defs/Level"}}},
                "Saved": {"type": "object", "description": "A profile as saved."},
                "Level": {"type": "string"},
            },
        });
        let pointers = ConfigPointers::from([
            ("Profile".to_owned(), "See profile.".to_owned()),
            ("Saved".to_owned(), "See saved.".to_owned()),
        ]);
        assert_eq!(
            leaned(schema, &pointers),
            json!({
                "type": "object",
                "properties": {
                    "draft": {"description": "See profile."},
                    "saved": {"description": "One to try. See saved."},
                },
            })
        );
    }
}
