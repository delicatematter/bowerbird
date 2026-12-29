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
/// with its description. An item's keys follow their list's (`media_paths.path`), as the UI's
/// hint ids do (`ui/src/hints.ts`).
fn labeled<'a>(
    whose: &str,
    under: &str,
    fields: &'a [Value],
    out: &mut Vec<(String, Option<&'a str>)>,
) {
    for field in fields {
        let key = field["key"].as_str().unwrap_or_default();
        // A list's or map's `item` has no label of its own; its keys do.
        if !key.is_empty() {
            out.push((
                format!("{whose}: {under}{key}"),
                field["description"].as_str(),
            ));
        }
        if let Some(children) = field["fields"].as_array() {
            labeled(whose, under, children, out);
        }
        if field["item"].is_object() {
            let item = format!("{under}{key}.");
            labeled(whose, &item, std::slice::from_ref(&field["item"]), out);
        }
    }
}

/// Every key the Settings form shows, with its description.
async fn form_keys(app: &crate::App) -> Vec<(String, Option<String>)> {
    use bowerbird_core::{CallContext, Caller};
    use serde_json::json;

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
        labeled("settings", "", fields, &mut keys);
    }
    for (kind, fields) in config["fields"].as_object().expect("fields by kind") {
        labeled(
            kind,
            "",
            fields.as_array().expect("a kind's fields"),
            &mut keys,
        );
    }
    keys.into_iter()
        .map(|(key, description)| (key, description.map(str::to_owned)))
        .collect()
}

#[tokio::test]
async fn every_key_the_settings_form_shows_is_described() {
    let (_dir, app) = crate::test_app();
    let keys = form_keys(&app).await;
    assert!(keys.len() > 50, "found the form's keys: {}", keys.len());
    let missing: Vec<&String> = keys
        .iter()
        .filter(|(_, description)| description.as_deref().is_none_or(|d| d.trim().is_empty()))
        .map(|(key, _)| key)
        .collect();
    assert!(
        missing.is_empty(),
        "a doc comment on each of these fields says what Bowerbird does with it: {missing:#?}"
    );
}

/// Each field in `fields` and under it, list items included, that a person types into and
/// that has no `example` for its empty input. A number shows none.
fn without_example(whose: &str, fields: &[Value], out: &mut Vec<String>) {
    const TYPED: [&str; 7] = [
        "text",
        "span",
        "size",
        "rate",
        "size_per",
        "percent",
        "frequency",
    ];
    for field in fields {
        let shape = field["shape"].as_str().unwrap_or_default();
        if TYPED.contains(&shape) && field["example"].is_null() {
            out.push(format!(
                "{whose}: {}",
                field["key"].as_str().unwrap_or_default()
            ));
        }
        let whose = match field["key"].as_str() {
            Some(key) if !key.is_empty() => format!("{whose}: {key}"),
            _ => whose.to_owned(),
        };
        if let Some(children) = field["fields"].as_array() {
            without_example(&whose, children, out);
        }
        if field["item"].is_object() {
            without_example(&whose, std::slice::from_ref(&field["item"]), out);
        }
    }
}

/// Every typed field shows its form before anything is typed.
#[tokio::test]
async fn every_typed_key_has_an_example() {
    use bowerbird_core::{CallContext, Caller};

    let (_dir, app) = crate::test_app();
    let call = |name: &'static str| {
        let context = CallContext {
            caller: Caller::User(bowerbird_core::id::UserId::generate()),
        };
        app.registry.call(context, name, serde_json::json!({}))
    };
    let settings = call("settings_get").await.expect("settings_get answers");
    let config = call("config_schema").await.expect("config_schema answers");
    let mut missing = Vec::new();
    without_example(
        "settings",
        settings["fields"].as_array().expect("fields"),
        &mut missing,
    );
    for (kind, fields) in config["fields"].as_object().expect("fields by kind") {
        // No page edits an Adapter: agents write them.
        if kind != "adapter" {
            without_example(
                kind,
                fields.as_array().expect("a kind's fields"),
                &mut missing,
            );
        }
    }
    assert!(
        missing.is_empty(),
        "give each a #[schemars(example = ...)] in the form it takes: {missing:#?}"
    );
}

/// Every tooltip written in Rust, by key:the first paragraph of each Settings, Config and
/// Schedule description. Later paragraphs are for agents.
async fn tooltips(app: &crate::App) -> std::collections::BTreeMap<String, String> {
    let mut descriptions: Vec<(String, String)> = form_keys(app)
        .await
        .into_iter()
        .filter_map(|(key, description)| Some((key, description?)))
        .collect();
    for schedule in bowerbird_engine::schedules::SCHEDULE_DEFAULTS {
        descriptions.push((
            format!("schedule: {}", schedule.name.as_str()),
            schedule.description.to_owned(),
        ));
    }
    descriptions
        .into_iter()
        .map(|(key, description)| {
            let tooltip = description.split("\n\n").next().unwrap_or_default();
            (key, tooltip.to_owned())
        })
        .collect()
}

/// The UI's copy check reads every tooltip written in Rust from `ui/scripts/tooltips.json`
/// (docs/conventions/writing.md); its length limit lives there. Rewrites a stale file and fails.
#[tokio::test]
async fn tooltips_are_current() {
    let (_dir, app) = crate::test_app();
    let mut rendered =
        serde_json::to_string_pretty(&tooltips(&app).await).expect("a map of strings");
    rendered.push('\n');
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ui/scripts/tooltips.json");
    if std::fs::read_to_string(&path).ok().as_deref() != Some(rendered.as_str()) {
        std::fs::write(&path, &rendered).expect("tooltips.json is writable");
        panic!("ui/scripts/tooltips.json was stale and is now rewritten; commit it");
    }
}

/// How `tooltip` is more than one sentence, if it is.
fn not_one_sentence(tooltip: &str) -> Option<&'static str> {
    if tooltip.contains(';') {
        return Some("a semicolon");
    }
    // A full stop inside `code` (`a.b`) or a number (2.5) ends no sentence.
    let prose = tooltip.split('`').step_by(2).collect::<Vec<_>>().join(" ");
    let inner = prose.trim_end().trim_end_matches(['.', '?', '!']);
    [". ", "? ", "! "]
        .iter()
        .any(|end| inner.contains(end))
        .then_some("more than one sentence")
}

const LONGER: &[&str] = &[
    "settings: qbittorrent.path_mappings",
    "settings: transmission.path_mappings",
    "settings: deluge.path_mappings",
    "settings: rtorrent.path_mappings",
    "jellyfin_sink: path_mappings",
    "plex_server: path_mappings",
];

#[tokio::test]
async fn every_tooltip_is_one_sentence() {
    let (_dir, app) = crate::test_app();
    let long: Vec<String> = tooltips(&app)
        .await
        .into_iter()
        // These say in full what a path mapping is for.
        .filter(|(key, _)| !LONGER.contains(&key.as_str()))
        .filter_map(|(key, tooltip)| {
            not_one_sentence(&tooltip).map(|why| format!("{key} ({why}): {tooltip}"))
        })
        .collect();
    assert!(
        long.is_empty(),
        "one sentence (docs/conventions/writing.md); detail for agents goes in a later paragraph: {long:#?}"
    );
}

#[test]
fn not_one_sentence_catches_each_fault() {
    let fault = |tooltip| not_one_sentence(tooltip).unwrap_or_default();
    assert_eq!(
        fault("Failed downloads in a row before it asks for help."),
        ""
    );
    assert_eq!(fault("Uses `a.b` at 2.5 per second."), "");
    assert_eq!(
        fault("Days to keep Activity. 0 keeps it forever."),
        "more than one sentence"
    );
    assert_eq!(fault("Keep seeding; or remove"), "a semicolon");
}
