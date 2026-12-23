//! Every operation that changes state, so a new one fails here until someone has asked how
//! other windows and Sinks hear of it: an Event, a Nudge, or neither.

const WRITES: &[&str] = &[
    "want_add",
    "new_want_profile_set",
    "want_rescope",
    "want_set",
    "want_cancel",
    "want_match",
    "want_search",
    "title_set",
    "title_save",
    "title_remove",
    "title_move",
    "task_add",
    "task_cancel",
    "title_refresh",
    "tag_add",
    "tag_remove",
    "refusal_clear",
    "download_cancel",
    "sign_in_hold_clear",
    "indexer_test",
    "warning_answer",
    "warning_dismiss",
    "library_scan",
    "library_adopt",
    "library_ignore",
    "library_search",
    "settings_save",
    "onboarding_skip",
    "onboarding_profiles",
    "schedule_set",
    "schedule_run",
    "import_run",
    "import_rescan",
    "cache_clear",
    "install_rotate",
    "user_add",
    "user_set",
    "user_remove",
    "token_add",
    "token_remove",
    "secret_remove",
    "adapter_fixture_keep",
    "adapter_fixture_remove",
];

#[test]
fn every_write_is_heard() {
    let (_dir, app) = crate::test_app();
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
