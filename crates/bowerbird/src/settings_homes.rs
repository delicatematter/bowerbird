//! Every setting key and Config kind the server describes has exactly one Settings subpage
//! in the UI, as `ui/src/settings-homes.json` says. A new key fails here until it gets one.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use bowerbird_core::{CallContext, Caller};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
struct Home {
    settings: Vec<String>,
    config: Vec<String>,
}

/// Every value under `key` by dotted key, as the UI lists them; lists stay one value.
fn leaves(key: &str, value: &Value, out: &mut Vec<String>) {
    if let Value::Object(map) = value
        && !map.is_empty()
    {
        for (name, inner) in map {
            leaves(&format!("{key}.{name}"), inner, out);
        }
        return;
    }
    out.push(key.to_owned());
}

/// The subpage whose prefix is the longest that `key` falls under; as the UI's `homeOf` does.
fn home_of<'a>(key: &str, homes: &'a BTreeMap<String, Home>) -> Option<(&'a str, &'a str)> {
    homes
        .iter()
        .flat_map(|(page, home)| {
            home.settings
                .iter()
                .map(move |p| (page.as_str(), p.as_str()))
        })
        .filter(|(_, prefix)| key == *prefix || key.starts_with(&format!("{prefix}.")))
        .max_by_key(|(_, prefix)| prefix.len())
}

#[tokio::test]
async fn every_setting_and_config_kind_has_one_settings_subpage() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ui/src/settings-homes.json");
    let text = fs::read_to_string(&path).expect("settings-homes.json is readable");
    let homes: BTreeMap<String, Home> = serde_json::from_str(&text).expect("it parses");
    let (_dir, app) = crate::test_app();
    let context = || CallContext {
        caller: Caller::User(bowerbird_core::id::UserId::generate()),
    };
    let settings = app
        .registry
        .call(context(), "settings_get", json!({}))
        .await
        .expect("settings_get answers");
    let mut keys = Vec::new();
    for (section, value) in settings["values"].as_object().expect("values is an object") {
        leaves(section, value, &mut keys);
    }

    let homeless: Vec<&String> = keys
        .iter()
        .filter(|key| home_of(key, &homes).is_none())
        .collect();
    assert!(
        homeless.is_empty(),
        "no Settings subpage for {homeless:?}: add each to a page in ui/src/settings-homes.json"
    );
    let mut prefixes = BTreeMap::new();
    for (page, home) in &homes {
        for prefix in &home.settings {
            let before = prefixes.insert(prefix.as_str(), page.as_str());
            assert!(before.is_none(), "{prefix} is on {page} and {before:?}");
            let used = keys
                .iter()
                .any(|key| home_of(key, &homes) == Some((page.as_str(), prefix.as_str())));
            assert!(used, "{prefix} on {page} is no setting's home");
        }
    }

    let schemas = app
        .registry
        .call(context(), "config_schema", json!({}))
        .await
        .expect("config_schema answers");
    let kinds: Vec<&String> = schemas["kinds"]
        .as_object()
        .expect("kinds is an object")
        .keys()
        .collect();
    let mut placed: Vec<&String> = homes.values().flat_map(|home| &home.config).collect();
    placed.sort();
    assert_eq!(
        placed, kinds,
        "each config kind on exactly one page in ui/src/settings-homes.json"
    );
}

#[tokio::test]
async fn settings_get_answers_the_section_asked_for_and_names_them_all_for_an_unknown_one() {
    let (_dir, app) = crate::test_app();
    let get = async |input: Value| {
        let caller = Caller::User(bowerbird_core::id::UserId::generate());
        let context = CallContext { caller };
        app.registry.call(context, "settings_get", input).await
    };
    let all = get(json!({})).await.expect("every section");
    let sections = all["fields"].as_array().expect("fields is an array");
    assert!(sections.len() > 1);
    for field in sections {
        let key = field["key"].as_str().expect("a key");
        let one = get(json!({"section": key})).await.expect(key);
        assert_eq!(one["fields"], json!([field]), "{key}");
        assert_eq!(one["values"], json!({key: all["values"][key]}), "{key}");
        let unknown = format!("{key}s_");
        let refused = get(json!({"section": unknown})).await.expect_err("unknown");
        assert!(refused.message.contains(key), "{}", refused.message);
    }
}

/// A Tracker's page draws each Field under the section that names it, so a new one would be
/// missing from it.
#[tokio::test]
async fn every_tracker_field_has_one_section_on_its_page() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ui/src/tracker-sections.json");
    let text = fs::read_to_string(&path).expect("tracker-sections.json is readable");
    let sections: BTreeMap<String, Vec<String>> = serde_json::from_str(&text).expect("it parses");
    let (_dir, app) = crate::test_app();
    let context = CallContext {
        caller: Caller::User(bowerbird_core::id::UserId::generate()),
    };
    let schemas = app
        .registry
        .call(context, "config_schema", json!({}))
        .await
        .expect("config_schema answers");
    let mut fields: Vec<&str> = schemas["fields"]["tracker"]
        .as_array()
        .expect("the tracker kind has fields")
        .iter()
        .map(|field| field["key"].as_str().expect("a field has a key"))
        .collect();
    fields.sort_unstable();
    // The Site section ends with the keys its Adapter names.
    let mut drawn: Vec<&str> = sections.values().flatten().map(String::as_str).collect();
    drawn.push("*");
    drawn.sort_unstable();
    assert_eq!(
        drawn, fields,
        "each tracker field in ui/src/tracker-sections.json"
    );
}
