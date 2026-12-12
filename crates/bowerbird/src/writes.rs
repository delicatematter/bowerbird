//! Every operation that changes state says how other windows and Sinks hear of it: the
//! Event it logs, the Nudge it sends, or why neither. A new one fails here until listed.

use std::collections::BTreeMap;

use bowerbird_settings::Settings;

const WRITES: &[(&str, &str)] = &[
    ("want_add", "event want_added"),
    ("want_live", "event want_changed"),
    ("want_rescope", "event want_rescoped"),
    (
        "want_set",
        "event want_changed, or title_changed once the Want is fulfilled; nudge job, per Job judged or started",
    ),
    ("want_cancel", "event want_cancelled"),
    (
        "want_match",
        "event want_matched, or want_changed when it needs a pick",
    ),
    ("want_search", "nudge job, per Job started"),
    ("title_set", "event title_changed"),
    ("title_remove", "event title_removed"),
    (
        "title_refresh",
        "nudge title; event want_added when a followed show gets a Want; \
         event title_changed when it matches a Title a scan adopted",
    ),
    ("tag_add", "event tag_added"),
    ("tag_remove", "event tag_removed"),
    ("refusal_clear", "event refusal_cleared"),
    ("warning_answer", "event warning_answered"),
    ("warning_dismiss", "event warning_dismissed"),
    (
        "library_scan",
        "event library_scanned when it changed something, warning_raised when it refused a Root; nudge scan",
    ),
    ("library_adopt", "event library_adopted"),
    ("library_ignore", "event library_ignored"),
    ("config_apply", "event config_applied"),
    ("root_add", "event config_applied"),
    (
        "settings_save",
        "event settings_saved; config_applied when it changes Config items",
    ),
    ("onboarding_skip", "event onboarding_skipped"),
    ("schedule_set", "event schedule_changed"),
    (
        "schedule_run",
        "event schedule_ran when the run ends, unless it did nothing; nudge schedule",
    ),
    (
        "import_run",
        "nudge import while it runs; event import_finished, once per run that changed something",
    ),
    (
        "place_file",
        "none: a local disk check, outside the Library",
    ),
    ("cache_clear", "none: no page shows the cache"),
    ("user_add", "none: no page lists Users"),
    ("user_set", "none: no page lists Users"),
    ("user_remove", "none: no page lists Users"),
    // Activity is shared by every User; a Token is its owner's business.
    ("token_add", "none: only its owner's Account page shows it"),
    (
        "token_remove",
        "none: only its owner's Account page shows it",
    ),
];

#[test]
fn every_write_is_heard() {
    let app = crate::app(Settings::defaults().expect("defaults load")).expect("app builds");
    let listed: BTreeMap<&str, &str> = WRITES.iter().copied().collect();
    let writes: Vec<&str> = app
        .registry
        .iter()
        .filter(|spec| !spec.read_only)
        .map(|spec| spec.name)
        .collect();
    let unlisted: Vec<&&str> = writes
        .iter()
        .filter(|name| !listed.contains_key(*name))
        .collect();
    assert!(
        unlisted.is_empty(),
        "say in WRITES how other windows hear of these: {unlisted:?}"
    );
    let stale: Vec<&&str> = listed
        .keys()
        .filter(|name| !writes.contains(name))
        .collect();
    assert!(stale.is_empty(), "no longer write operations: {stale:?}");
}
