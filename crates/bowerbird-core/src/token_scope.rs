//! What a Token may do, and the scope of each operation.

crate::text_enum! {
    /// One thing a token is allowed: a token has at least one, and none brings another.
    #[derive(PartialOrd, Ord)]
    pub enum TokenScope ("scope") {
        Read = "read",
        Request = "request",
        Manage = "manage",
        Delete = "delete",
        Metrics = "metrics",
    }
}

/// The scope of every operation: the one place it is said. An operation missing here needs
/// every scope. An input that does more also answers `Operation::also_needs`.
pub const OPERATIONS: &[(TokenScope, &[&str])] = &[
    (
        TokenScope::Read,
        &[
            "adapter_check",
            "adapter_contract",
            "adapter_fixture_list",
            "adapter_list",
            "automation_check",
            "automation_list",
            "cache_stats",
            "cleanup_list",
            "compare_list",
            "compare_test",
            "config_list",
            "config_schema",
            "download_folder_list",
            "download_list",
            "event_list",
            "feed_list",
            "feedback_list",
            "import_get",
            "indexer_response",
            "jellyfin_test",
            "job_get",
            "job_list",
            "library_search_get",
            "library_unmatched",
            "list_test",
            "match_attempt_list",
            "media_path_list",
            "metadata_lookup",
            "metadata_search",
            "onboarding_get",
            "plex_test",
            "profile_check",
            "profile_list",
            "relay_about",
            "release_explain",
            "release_parse",
            "release_rank",
            "schedule_list",
            "secret_list",
            "settings_get",
            "shadow_plan",
            "sink_list",
            "system_info",
            "task_list",
            "title_explain_placement",
            "title_list",
            "title_list_refusals",
            "title_list_tags",
            "title_list_wanted",
            "title_read",
            "token_list",
            "tracker_list",
            "user_list",
            "warning_get",
            "warning_list",
            "webhook_key_get",
        ],
    ),
    (
        TokenScope::Request,
        &[
            "feedback_add",
            "library_search",
            "new_want_profile_set",
            "task_add",
            "task_cancel",
            "task_run",
            "title_cancel",
            "title_cancel_download",
            "title_clear_refusals",
            "title_create",
            // Changes nothing, but asks every tracker.
            "title_list_releases",
            "title_refresh",
            "title_search",
            "title_set_pick",
            "title_set_profile",
            "title_update",
            "warning_answer",
            "warning_dismiss",
        ],
    ),
    (
        TokenScope::Manage,
        &[
            "adapter_fixture_keep",
            "adapter_fixture_remove",
            "cache_clear",
            // These only look, but at any folder of the server or any address.
            "folder_list",
            "import_check",
            "import_folder_check",
            "list_preview",
            "prowlarr_test",
            "import_rescan",
            "import_run",
            "indexer_test",
            "install_rotate",
            "library_adopt",
            "library_ignore",
            "library_scan",
            "media_path_check",
            "onboarding_skip",
            "schedule_run",
            "schedule_set",
            "secret_remove",
            "settings_save",
            "shadow_leave",
            "sign_in_hold_clear",
            "title_move",
            "token_add",
            "token_remove",
            "token_set",
            "user_add",
            "user_remove",
            "user_set",
            "webhook_key_rotate",
        ],
    ),
    (TokenScope::Delete, &["cleanup_approve", "title_delete"]),
];

impl TokenScope {
    /// The scope a Token needs to call `operation`.
    pub fn of(operation: &str) -> Option<Self> {
        OPERATIONS
            .iter()
            .find(|(_, names)| names.contains(&operation))
            .map(|(scope, _)| *scope)
    }
}

/// `scope read`, `scopes manage and delete`.
pub fn scope_words(scopes: &[TokenScope]) -> String {
    match scopes {
        [one] => format!("scope {one}"),
        [first @ .., last] => {
            let first: Vec<_> = first.iter().map(|scope| scope.as_str()).collect();
            format!("scopes {} and {last}", first.join(", "))
        }
        [] => "no scope".to_owned(),
    }
}
