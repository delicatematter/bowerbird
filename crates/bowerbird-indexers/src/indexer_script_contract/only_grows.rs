//! The served contract against `contract.json`: what a saved script may use is only added
//! to. Rewrite the file with
//! `BOWERBIRD_WRITE_CONTRACT=1 cargo test -p bowerbird-indexers the_contract_only_grows`.

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use serde_json::{Map, Value, json};

use super::tests::contract;

/// What a script is written against. Prose and `limits` are left out: rewording breaks no
/// script, and a limit is a number the host tunes and serves live.
fn shape() -> Value {
    let served = contract(None).unwrap();
    let functions: Map<String, Value> = served
        .functions
        .iter()
        .map(|function| {
            let entry = json!({
                "required": function.required,
                "input": bare(&function.input),
                "output": bare(&function.output),
            });
            (function.name.to_owned(), entry)
        })
        .collect();
    json!({
        "functions": functions,
        "host_functions": served.host_functions.iter().map(|f| f.signature).collect::<Vec<_>>(),
        "failures": served.failures.iter().map(|f| f.signature.clone()).collect::<Vec<_>>(),
        "header": bare(&served.header),
    })
}

/// `schema` with every `$ref` inlined and `title` and `description` dropped, so renaming a
/// Rust type or rewording a doc comment changes nothing.
fn bare(schema: &Value) -> Value {
    let defs = schema.get("$defs").cloned().unwrap_or(Value::Null);
    inline(schema, &defs, &mut Vec::new())
}

fn inline(value: &Value, defs: &Value, open: &mut Vec<String>) -> Value {
    match value {
        Value::Object(map) => {
            if let Some(Value::String(reference)) = map.get("$ref") {
                let name = reference.trim_start_matches("#/$defs/").to_owned();
                // A type that holds itself stays a reference.
                if open.contains(&name) {
                    return json!({ "$ref": name });
                }
                open.push(name.clone());
                let inlined = inline(&defs[&name], defs, open);
                open.pop();
                return inlined;
            }
            let kept = map.iter().filter(|(key, value)| {
                *key != "$defs"
                    && !(matches!(key.as_str(), "description" | "title") && value.is_string())
            });
            Value::Object(
                kept.map(|(key, value)| (key.clone(), inline(value, defs, open)))
                    .collect(),
            )
        }
        Value::Array(items) => Value::Array(items.iter().map(|v| inline(v, defs, open)).collect()),
        other => other.clone(),
    }
}

/// What `now` lost from `then` (a saved script may break) and what it gained.
#[derive(Debug, Default, PartialEq)]
struct Changes {
    lost: Vec<String>,
    gained: Vec<String>,
}

fn compare(path: &str, then: &Value, now: &Value, changes: &mut Changes) {
    match (then, now) {
        (Value::Object(then), Value::Object(now)) => {
            for (key, old) in then {
                let at = format!("{path}.{key}");
                match now.get(key) {
                    Some(new) => compare(&at, old, new, changes),
                    None => changes.lost.push(format!("{at} is gone")),
                }
            }
            let added = now.keys().filter(|key| !then.contains_key(*key));
            changes
                .gained
                .extend(added.map(|key| format!("{path}.{key} is new")));
        }
        (Value::Array(then), Value::Array(now)) if all_scalars(then) && all_scalars(now) => {
            let old: BTreeSet<String> = then.iter().map(Value::to_string).collect();
            let new: BTreeSet<String> = now.iter().map(Value::to_string).collect();
            let gone = old.difference(&new);
            changes
                .lost
                .extend(gone.map(|value| format!("{path} no longer holds {value}")));
            let added = new.difference(&old);
            changes
                .gained
                .extend(added.map(|value| format!("{path} now holds {value}")));
        }
        (Value::Array(then), Value::Array(now)) => {
            for (index, old) in then.iter().enumerate() {
                let at = format!("{path}[{index}]");
                match now.get(index) {
                    Some(new) => compare(&at, old, new, changes),
                    None => changes.lost.push(format!("{at} is gone")),
                }
            }
            let added = (then.len()..now.len()).map(|index| format!("{path}[{index}] is new"));
            changes.gained.extend(added);
        }
        (then, now) if then == now => {}
        (then, now) => changes.lost.push(format!("{path} was {then}, now {now}")),
    }
}

fn all_scalars(items: &[Value]) -> bool {
    items
        .iter()
        .all(|item| !item.is_object() && !item.is_array())
}

fn changes(then: &Value, now: &Value) -> Changes {
    let mut changes = Changes::default();
    compare("contract", then, now, &mut changes);
    changes.lost.sort();
    changes.gained.sort();
    changes
}

#[test]
fn the_contract_only_grows() {
    let file = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("contract.json");
    let now = shape();
    if std::env::var_os("BOWERBIRD_WRITE_CONTRACT").is_some() {
        let text = serde_json::to_string_pretty(&now).unwrap();
        fs::write(&file, format!("{text}\n")).unwrap();
        return;
    }
    let then: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
    let Changes { lost, gained } = changes(&then, &now);
    assert!(
        lost.is_empty(),
        "Indexer scripts saved in an operator's Config use what the contract served; this \
         change takes it away, so such a script stops working:\n  {}\nKeep it, or add \
         beside it.",
        lost.join("\n  ")
    );
    assert!(
        gained.is_empty(),
        "the contract grew:\n  {}\nIf meant, rewrite contract.json with \
         BOWERBIRD_WRITE_CONTRACT=1 cargo test -p bowerbird-indexers the_contract_only_grows",
        gained.join("\n  ")
    );
}

#[test]
fn removed_and_retyped_are_lost_added_is_gained() {
    let then = json!({
        "host_functions": ["html(body: string) -> HtmlNode", "url_encode(text: string) -> string"],
        "fields": { "size": { "type": "integer" }, "name": { "type": "string" } },
        "anyOf": [{ "type": "string" }],
    });
    let now = json!({
        "host_functions": ["url_encode(text: string) -> string", "sha1(text: string) -> string"],
        "fields": { "size": { "type": "string" }, "link": { "type": "string" } },
        "anyOf": [{ "type": "string" }, { "type": "null" }],
    });
    assert_eq!(
        changes(&then, &now),
        Changes {
            lost: vec![
                "contract.fields.name is gone".to_owned(),
                r#"contract.fields.size.type was "integer", now "string""#.to_owned(),
                r#"contract.host_functions no longer holds "html(body: string) -> HtmlNode""#
                    .to_owned(),
            ],
            gained: vec![
                "contract.anyOf[1] is new".to_owned(),
                "contract.fields.link is new".to_owned(),
                r#"contract.host_functions now holds "sha1(text: string) -> string""#.to_owned(),
            ],
        }
    );
}

#[test]
fn a_renamed_type_or_reworded_doc_is_no_change() {
    let then = json!({
        "$defs": { "Listing": { "title": "Listing", "description": "one row", "type": "object" } },
        "items": { "$ref": "#/$defs/Listing" },
    });
    let now = json!({
        "$defs": { "Row": { "title": "Row", "description": "a row", "type": "object" } },
        "items": { "$ref": "#/$defs/Row" },
    });
    assert_eq!(bare(&then), bare(&now));
}
