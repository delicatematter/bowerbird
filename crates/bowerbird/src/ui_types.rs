//! Renders `ui/src/types.ts` from the registry's JSON Schemas, so a renamed or added field
//! fails the UI's typecheck instead of the browser, and lists the operations that only read.
//! The test rewrites a stale file and fails, so CI catches a forgotten commit.
//!
//! Handles the subset schemars emits: `$ref`, `const`, `enum`, `oneOf`/`anyOf`,
//! `properties`, `items`, `additionalProperties` and `type` (one or a list).

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use bowerbird_core::{FreeText, Registry, TRACKER_STEP, ToolClass};
use schemars::JsonSchema;
use schemars::generate::SchemaSettings;
use serde_json::{Map, Value};

use crate::answers::with_breaks;

const HEADER: &str =
    "// Generated from the operations' JSON Schemas by `cargo test -p bowerbird ui_types`.
// Do not edit: change the Rust type and rerun the test.
import type { FreeText } from \"./free-text.ts\";
";

type Renames = BTreeMap<String, String>;

/// What the pages read outside an operation's answer: the sign-in routes, the Live stream's
/// Nudges, an error body and the metadata, TheTVDB and pages settings.
pub(crate) fn served() -> Vec<(String, Value)> {
    vec![
        served_schema::<bowerbird_auth::SessionState>(),
        served_schema::<bowerbird_auth::SignedIn>(),
        served_schema::<bowerbird_auth::SignedOut>(),
        served_schema::<bowerbird_auth::OidcStarted>(),
        served_schema::<bowerbird_auth::Agent>(),
        served_schema::<bowerbird_auth::Consented>(),
        served_schema::<bowerbird_core::Nudge>(),
        served_schema::<bowerbird_core::JobStep>(),
        served_schema::<bowerbird_core::FileFault>(),
        served_schema::<bowerbird_http::NoAnswer>(),
        served_schema::<bowerbird_core::OperationError>(),
        served_schema::<bowerbird_metadata::MetadataSettings>(),
        served_schema::<bowerbird_metadata::tvdb::TvdbSettings>(),
        served_schema::<crate::appearance::AppearanceSettings>(),
    ]
}

/// A type's name, and its schema as the registry makes an output's.
pub(crate) fn served_schema<T: JsonSchema>() -> (String, Value) {
    let mut schema = SchemaSettings::draft2020_12()
        .for_serialize()
        .into_generator()
        .into_root_schema_for::<T>()
        .to_value();
    let title = schema.as_object_mut().and_then(|object| {
        bowerbird_core::operation::compact_schema(object);
        object.remove("title")
    });
    match title {
        Some(Value::String(name)) => (name, schema),
        other => panic!("a served type's schema has no title: {other:?}"),
    }
}

/// The type of what the operation `name` answers.
pub(crate) fn output_name(name: &str) -> String {
    format!("{}Output", pascal(name))
}

/// Every operation's input and output and each served type, plus each `$defs` entry once.
/// An input definition that differs from the output one of the same name (defaults make
/// fields optional) gets an `Input` suffix.
fn render(registry: &Registry) -> String {
    let mut defs: BTreeMap<String, (Value, Renames)> = BTreeMap::new();
    let mut roots: Vec<(String, Value, Renames)> = Vec::new();
    for spec in registry.iter() {
        let name = output_name(spec.name);
        let schema = Value::Object((*spec.output_schema).clone());
        let schema = with_breaks(&name, schema);
        let renames = collect(&schema, false, &mut defs);
        roots.push((name, schema, renames));
    }
    for spec in registry.iter() {
        let schema = Value::Object((*spec.input_schema).clone());
        let renames = collect(&schema, true, &mut defs);
        roots.push((format!("{}Input", pascal(spec.name)), schema, renames));
    }
    for (name, schema) in served() {
        let schema = with_breaks(&name, schema);
        let renames = collect(&schema, false, &mut defs);
        if let Some((known, _)) = defs.get(&name) {
            let mut bare = schema.clone();
            if let Some(object) = bare.as_object_mut() {
                object.remove("$defs");
            }
            assert!(
                *known == bare,
                "served type {name} differs from the $defs entry of that name"
            );
            continue;
        }
        roots.push((name, schema, renames));
    }
    let mut out = String::from(HEADER);
    for (name, (schema, renames)) in &defs {
        declare(&mut out, name, schema, renames);
    }
    for (name, schema, renames) in &roots {
        assert!(
            !defs.contains_key(name),
            "{name} is both an operation's root and a $defs entry"
        );
        declare(&mut out, name, schema, renames);
    }
    // The UI tries these again while the server restarts, never a write: by class, so
    // `media_path_check` too, which removes the test files it writes.
    let reads: Vec<String> = registry
        .iter()
        .filter(|spec| matches!(spec.class, ToolClass::Read | ToolClass::LiveRead))
        .map(|spec| format!("  {:?},\n", spec.name))
        .collect();
    let _ = write!(
        out,
        "\n/** The operations that change nothing. */\nexport const READ_OPERATIONS: readonly string[] = [\n{}];\n",
        reads.concat()
    );
    let _ = write!(
        out,
        "\n/** How the name of each search of a tracker starts. */\nexport const TRACKER_STEP = {TRACKER_STEP:?};\n"
    );
    out
}

/// Adds `schema`'s `$defs` to `defs`; returns the renames its `$ref`s follow.
fn collect(schema: &Value, input: bool, defs: &mut BTreeMap<String, (Value, Renames)>) -> Renames {
    let Some(Value::Object(local)) = schema.get("$defs") else {
        return Renames::new();
    };
    let mut renames = Renames::new();
    for (name, def) in local {
        if defs.get(name).is_some_and(|(known, _)| known != def) {
            assert!(
                input,
                "output type {name} differs between operations; rename one in Rust"
            );
            renames.insert(name.clone(), format!("{name}Input"));
        }
    }
    for (name, def) in local {
        let name = renames.get(name).unwrap_or(name);
        match defs.get(name) {
            Some((known, _)) => assert!(known == def, "{name} differs between operations"),
            None => {
                defs.insert(name.clone(), (def.clone(), renames.clone()));
            }
        }
    }
    renames
}

fn declare(out: &mut String, name: &str, schema: &Value, renames: &Renames) {
    out.push('\n');
    doc(out, schema, 0);
    let _ = writeln!(out, "export type {name} = {};", ts(schema, renames, 0));
}

fn doc(out: &mut String, schema: &Value, depth: usize) {
    let Some(text) = schema.get("description").and_then(Value::as_str) else {
        return;
    };
    let indent = "  ".repeat(depth);
    let text = text.replace("*/", "*\\/");
    let lines: Vec<&str> = text.lines().collect();
    if let [line] = lines.as_slice() {
        let _ = writeln!(out, "{indent}/** {line} */");
        return;
    }
    let _ = writeln!(out, "{indent}/**");
    for line in lines {
        let _ = writeln!(out, "{indent} * {line}");
    }
    let _ = writeln!(out, "{indent} */");
}

fn ts(schema: &Value, renames: &Renames, depth: usize) -> String {
    let object = match schema {
        Value::Bool(false) => return "never".to_owned(),
        Value::Object(object) => object,
        _ => return "unknown".to_owned(),
    };
    if let Some(Value::String(reference)) = object.get("$ref") {
        let name = reference.trim_start_matches("#/$defs/");
        let name = renames
            .get(name)
            .cloned()
            .unwrap_or_else(|| name.to_owned());
        // An internally tagged newtype variant: its tag beside the struct it holds.
        return match object.get("properties") {
            Some(_) => format!("{name} & {}", shape(object, renames, depth)),
            None => name,
        };
    }
    if let Some(value) = object.get("const") {
        return value.to_string();
    }
    if let Some(Value::Array(values)) = object.get("enum") {
        let values: Vec<String> = values.iter().map(Value::to_string).collect();
        return values.join(" | ");
    }
    if let Some(Value::Array(variants)) = object.get("oneOf").or_else(|| object.get("anyOf")) {
        let variants: Vec<String> = variants
            .iter()
            .map(|variant| ts(variant, renames, depth))
            .collect();
        let union = variants.join(" | ");
        // A flattened enum: the struct's own fields beside the variants.
        return match object.get("properties") {
            Some(_) => format!("{} & ({union})", shape(object, renames, depth)),
            None => union,
        };
    }
    match object.get("type") {
        Some(Value::Array(types)) => {
            let types: Vec<String> = types
                .iter()
                .filter_map(Value::as_str)
                .map(|kind| primitive(kind, object, renames, depth))
                .collect();
            types.join(" | ")
        }
        Some(Value::String(kind)) => primitive(kind, object, renames, depth),
        _ if object.contains_key("properties") => shape(object, renames, depth),
        _ => "unknown".to_owned(),
    }
}

fn primitive(kind: &str, object: &Map<String, Value>, renames: &Renames, depth: usize) -> String {
    match kind {
        "string" => match object.get("format").and_then(Value::as_str) {
            Some(FreeText::FORMAT) => "FreeText".to_owned(),
            _ => "string".to_owned(),
        },
        "integer" | "number" => "number".to_owned(),
        "boolean" => "boolean".to_owned(),
        "null" => "null".to_owned(),
        "array" => {
            let items = object
                .get("items")
                .map_or_else(|| "unknown".to_owned(), |items| ts(items, renames, depth));
            if items.contains(' ') {
                format!("Array<{items}>")
            } else {
                format!("{items}[]")
            }
        }
        "object" => shape(object, renames, depth),
        _ => "unknown".to_owned(),
    }
}

fn shape(object: &Map<String, Value>, renames: &Renames, depth: usize) -> String {
    let properties = match object.get("properties") {
        Some(Value::Object(properties)) if !properties.is_empty() => properties,
        _ => {
            // A map whose keys have a pattern, e.g. Secret names.
            if let Some(Value::Object(patterns)) = object.get("patternProperties")
                && let [value] = patterns.values().collect::<Vec<_>>()[..]
            {
                return format!("Record<string, {}>", ts(value, renames, depth));
            }
            return match object.get("additionalProperties") {
                Some(Value::Bool(false)) => "Record<string, never>".to_owned(),
                Some(value @ Value::Object(_)) => {
                    format!("Record<string, {}>", ts(value, renames, depth))
                }
                _ => "Record<string, unknown>".to_owned(),
            };
        }
    };
    let required: Vec<&str> = match object.get("required") {
        Some(Value::Array(names)) => names.iter().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    };
    let indent = "  ".repeat(depth + 1);
    let mut out = String::from("{\n");
    for (name, schema) in properties {
        doc(&mut out, schema, depth + 1);
        let optional = if required.contains(&name.as_str()) {
            ""
        } else {
            "?"
        };
        let _ = writeln!(
            out,
            "{indent}{name}{optional}: {};",
            ts(schema, renames, depth + 1)
        );
    }
    let _ = write!(out, "{}}}", "  ".repeat(depth));
    out
}

fn pascal(snake: &str) -> String {
    snake
        .split('_')
        .map(|word| {
            let mut chars = word.chars();
            chars.next().map_or_else(String::new, |first| {
                format!("{}{}", first.to_ascii_uppercase(), chars.as_str())
            })
        })
        .collect()
}

#[test]
fn ui_types_are_current() {
    let (_dir, app) = crate::test_app();
    let rendered = render(&app.registry);
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ui/src/types.ts");
    if fs::read_to_string(&path).ok().as_deref() != Some(rendered.as_str()) {
        fs::write(&path, &rendered).expect("types.ts is writable");
        panic!("ui/src/types.ts was stale and is now rewritten; commit it");
    }
}
