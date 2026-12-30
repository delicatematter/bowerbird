//! Every operation that changes state, so a new one fails here until someone has asked how
//! other windows and Sinks hear of it: an Event, a Nudge, or neither.

const WRITES: &[&str] = &[
    "title_create",
    "new_want_profile_set",
    "title_set_profile",
    "title_set_pick",
    "title_cancel",
    "title_search",
    "title_update",
    "cleanup_approve",
    "title_delete",
    "title_move",
    "shadow_leave",
    "task_add",
    "task_cancel",
    "task_run",
    "title_refresh",
    "title_clear_refusals",
    "title_cancel_download",
    "sign_in_hold_clear",
    "indexer_test",
    "warning_answer",
    "warning_dismiss",
    "library_scan",
    "library_adopt",
    "library_ignore",
    "library_search",
    "media_path_check",
    "settings_save",
    "onboarding_skip",
    "schedule_set",
    "schedule_run",
    "import_run",
    "import_rescan",
    "cache_clear",
    "install_rotate",
    "webhook_key_rotate",
    "user_add",
    "user_set",
    "user_remove",
    "token_add",
    "token_set",
    "token_remove",
    "secret_remove",
    "adapter_fixture_keep",
    "feedback_add",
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
