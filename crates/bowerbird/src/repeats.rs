//! Every write answers `change`, null when it changed nothing, so an agent retrying a call
//! reads one field to learn whether it did anything. A new write fails here until it
//! does, or is listed below with why it need not.

use serde_json::Value;

const EXEMPT: &[(&str, &[&str])] = &[
    (
        "a repeat is not found or a conflict",
        &[
            "adapter_fixture_remove",
            "library_adopt",
            "secret_remove",
            "sign_in_hold_clear",
            "task_cancel",
            "title_move",
            "token_remove",
            "user_add",
            "user_remove",
            "warning_answer",
        ],
    ),
    (
        "each call does it again",
        &[
            "cache_clear",
            "import_rescan",
            "import_run",
            "tracker_test",
            "install_rotate",
            "library_scan",
            "library_search",
            "media_path_check",
            "schedule_run",
            "task_add",
            "title_refresh",
            "title_set_pick",
            "token_add",
            "title_search",
            "webhook_key_rotate",
        ],
    ),
];

#[test]
fn every_write_says_when_it_changed_nothing() {
    let (_dir, app) = crate::test_app();
    let exempt: Vec<&str> = EXEMPT
        .iter()
        .flat_map(|(_, names)| *names)
        .copied()
        .collect();
    let mut missing = Vec::new();
    let mut stale = Vec::new();
    for spec in app.registry.iter().filter(|spec| !spec.read_only) {
        let output = Value::Object((*spec.output_schema).clone());
        let has = output.pointer("/properties/change").is_some();
        let listed = exempt.contains(&spec.name);
        if !has && !listed {
            missing.push(spec.name);
        }
        if has && listed {
            stale.push(spec.name);
        }
    }
    let gone: Vec<&&str> = exempt
        .iter()
        .filter(|name| app.registry.get(name).is_none_or(|spec| spec.read_only))
        .collect();
    assert!(
        missing.is_empty(),
        "answer `change`, null when nothing changed, or say in EXEMPT why not: {missing:?}"
    );
    assert!(
        stale.is_empty() && gone.is_empty(),
        "no longer exempt: {stale:?} {gone:?}"
    );
}

#[tokio::test]
async fn a_repeated_skip_answers_change_null() {
    let (dir, app) = crate::test_app();
    let media = dir.path().join("media");
    std::fs::create_dir_all(&media).expect("media");
    crate::onboarding_steps::save_media_paths(&app.registry, &[("media", &media)]).await;
    let skip = || async {
        let context = bowerbird_core::CallContext {
            caller: bowerbird_core::Caller::User(bowerbird_core::id::UserId::generate()),
        };
        let answer = app.registry.call(context, "onboarding_skip", Value::Null);
        answer.await.expect("onboarding_skip answers")["change"].clone()
    };
    assert_eq!(skip().await, "skipped");
    assert_eq!(skip().await, Value::Null);
}
