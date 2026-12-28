//! Every read that answers a list pages it with `bowerbird_core::Page`, or says here why
//! it need not. A new one fails here until it does one or the other. Writes are left out:
//! they answer with what the call itself changed.

use std::collections::BTreeMap;

use bowerbird_core::Limit;
use serde_json::Value;

const UNPAGED: &[(&str, &str)] = &[
    ("automation_list", "Config, written by a person"),
    (
        "automation_check",
        "a handful of test events, and one per Title named",
    ),
    (
        "adapter_list",
        "Config: placed at setup or written by a person",
    ),
    ("adapter_fixture_list", "one Adapter's fixtures"),
    (
        "adapter_check",
        "at most 20 problems, and one per response given",
    ),
    ("cache_stats", "one per registered cache"),
    (
        "library_search_get",
        "the Titles a save judged anew, asked for with `rows`",
    ),
    ("config_list", "Config, written by a person"),
    ("config_schema", "one per Config kind"),
    ("feed_list", "one per Tracker in Config"),
    ("import_get", "the first 20 files outside every Media path"),
    ("tracker_list", "Config, written by a person"),
    ("indexer_response", "the last few, a handful at most"),
    ("adapter_contract", "fixed tables from the code"),
    ("jellyfin_test", "Config, written by a person"),
    ("plex_test", "Config, written by a person"),
    ("list_test", "Config, written by a person"),
    ("list_preview", "the fields of one List that would not save"),
    ("job_get", "one Job"),
    ("profile_check", "one Profile"),
    ("profile_list", "Config, written by a person"),
    ("title_list_refusals", "one Title"),
    ("relay_about", "one per source the relay passes through"),
    (
        "title_list_releases",
        "one search of each Tracker, one row per Release name",
    ),
    ("release_explain", "the Releases given"),
    (
        "release_rank",
        "one stored search, one row per Release name",
    ),
    ("release_parse", "one name"),
    ("media_path_list", "Config, written by a person"),
    (
        "onboarding_get",
        "at most the four Profiles setup asks about",
    ),
    ("schedule_list", "one per Schedule"),
    (
        "shadow_plan",
        "every Title not met: Switch to Active totals them",
    ),
    (
        "system_info",
        "one Hard error of each kind, and one per Config file, written by a person",
    ),
    ("secret_list", "one per Secret, set by a person"),
    ("settings_get", "one Field per setting, a fixed set"),
    ("sink_list", "Config, written by a person"),
    ("title_list_tags", "one Title"),
    ("title_read", "one Title"),
    ("metadata_lookup", "one Title"),
    (
        "metadata_search",
        "the metadata source's first page, or the 8 best `local` answers",
    ),
    ("token_list", "a household's agents"),
    ("user_list", "a household"),
    ("warning_get", "one Warning"),
];

/// Top-level output fields that hold a list or a map.
fn lists(output: &Value) -> Vec<&str> {
    let Some(Value::Object(properties)) = output.get("properties") else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for (name, property) in properties {
        let types = match property.get("type") {
            Some(Value::String(one)) => vec![one.as_str()],
            Some(Value::Array(all)) => all.iter().filter_map(Value::as_str).collect(),
            _ => Vec::new(),
        };
        let map = property
            .get("additionalProperties")
            .is_some_and(|more| more != &Value::Bool(false));
        if types.contains(&"array") || map {
            found.push(name.as_str());
        }
    }
    found
}

fn paged(input: &Value, output: &Value) -> bool {
    let limit = input.pointer("/properties/limit/description");
    let fields = ["items", "total", "next_offset"];
    limit == Some(&Value::from(Limit::DESCRIPTION))
        && fields
            .iter()
            .all(|field| output.pointer(&format!("/properties/{field}")).is_some())
}

#[test]
fn every_list_is_paged_or_says_why() {
    let (_dir, app) = crate::test_app();
    let listed: BTreeMap<&str, &str> = UNPAGED.iter().copied().collect();
    let mut unpaged = Vec::new();
    let mut stale = Vec::new();
    for spec in app.registry.iter() {
        let input = Value::Object((*spec.input_schema).clone());
        let output = Value::Object((*spec.output_schema).clone());
        let is_paged = paged(&input, &output);
        let has_list = spec.read_only && !lists(&output).is_empty();
        if input.pointer("/properties/limit").is_some() && !is_paged {
            unpaged.push(format!("{}: its own limit", spec.name));
        } else if has_list && !is_paged && !listed.contains_key(spec.name) {
            unpaged.push(format!("{}: {:?}", spec.name, lists(&output)));
        }
        if listed.contains_key(spec.name) && (is_paged || !has_list) {
            stale.push(spec.name);
        }
    }
    assert!(
        unpaged.is_empty(),
        "page these with bowerbird_core::Page, or say in UNPAGED why not: {unpaged:?}"
    );
    let gone: Vec<&&str> = listed
        .keys()
        .filter(|name| app.registry.get(name).is_none())
        .collect();
    assert!(
        stale.is_empty() && gone.is_empty(),
        "no longer unpaged lists: {stale:?} {gone:?}"
    );
}
