//! Every operation that changes state, so a new one fails here until someone has asked how
//! other windows and Sinks hear of it: an Event, a Nudge, or neither.

use bowerbird_settings::Settings;

const WRITES: &[&str] = &[
    "want_add",
    "want_live",
    "want_rescope",
    "want_set",
    "want_cancel",
    "want_match",
    "want_search",
    "title_set",
    "title_remove",
    "title_refresh",
    "tag_add",
    "tag_remove",
    "refusal_clear",
    "warning_answer",
    "warning_dismiss",
    "library_scan",
    "library_adopt",
    "library_ignore",
    "config_apply",
    "root_add",
    "settings_save",
    "onboarding_skip",
    "schedule_set",
    "schedule_run",
    "import_run",
    "place_file",
    "cache_clear",
    "user_add",
    "user_set",
    "user_remove",
    "token_add",
    "token_remove",
];

#[test]
fn every_write_is_heard() {
    let app = crate::app(Settings::defaults().expect("defaults load")).expect("app builds");
    let writes: Vec<&str> = app
        .registry
        .iter()
        .filter(|spec| !spec.read_only)
        .map(|spec| spec.name)
        .collect();
    let unlisted: Vec<&&str> = writes
        .iter()
        .filter(|name| !WRITES.contains(name))
        .collect();
    assert!(
        unlisted.is_empty(),
        "decide how other windows hear of these, then list them in WRITES: {unlisted:?}"
    );
    let stale: Vec<&&str> = WRITES
        .iter()
        .filter(|name| !writes.contains(name))
        .collect();
    assert!(stale.is_empty(), "no longer write operations: {stale:?}");
}
