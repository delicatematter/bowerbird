//! An operation that changes a Want, a Title or a Secret logs an Event naming its
//! Caller, signed in through a Session or a Token alike.

use std::path::Path;

use bowerbird_core::Caller;
use bowerbird_core::id::TokenId;
use serde_json::{Value, json};

use crate::testing::{call_as as call, first_user};

async fn start(dir: &Path) -> crate::App {
    crate::onboarding_steps::app_with_a_media_path(dir).await
}

/// The Want, Title and Secret writes, each by `caller`; the Events it logged, oldest first,
/// as `(name, by)`, and `event_list`'s `callers`.
async fn writes(app: &crate::App, caller: &Caller, show: &str) -> (Vec<(String, Value)>, Value) {
    let before = call(app, caller, "event_list", json!({"limit": 500})).await["total"]
        .as_u64()
        .expect("total");
    let want = call(
        app,
        caller,
        "title_create",
        json!({"kind": "show", "name": show, "profile_id": "1080p-compressed"}),
    )
    .await;
    let title_id = want["title"]["id"].clone();
    call(
        app,
        caller,
        "title_update",
        json!({"title_id": title_id, "new_episodes": false}),
    )
    .await;
    call(
        app,
        caller,
        "title_set_profile",
        json!({"title_id": title_id, "profile_id": "any"}),
    )
    .await;
    call(app, caller, "title_cancel", json!({"title_id": title_id})).await;
    call(
        app,
        caller,
        "title_set_profile",
        json!({"title_id": title_id, "profile_id": "1080p-compressed"}),
    )
    .await;
    let removal = json!({"title_id": title_id, "deletes_files": true});
    call(app, caller, "title_delete", removal).await;
    let secret = format!("spare.{}", show.to_lowercase());
    call(
        app,
        caller,
        "settings_save",
        json!({"secrets": {&secret: "x"}}),
    )
    .await;
    call(app, caller, "secret_remove", json!({"name": secret})).await;

    let listed = call(app, caller, "event_list", json!({"limit": 500})).await;
    let total = listed["total"].as_u64().expect("total");
    let fresh = usize::try_from(total - before).expect("fits");
    let mut events: Vec<(String, Value)> = listed["items"]
        .as_array()
        .expect("items")
        .iter()
        .take(fresh)
        .map(|event| {
            (
                event["name"].as_str().expect("name").to_owned(),
                event["by"].clone(),
            )
        })
        .collect();
    events.reverse();
    (events, listed["callers"].clone())
}

#[tokio::test]
async fn each_write_names_its_caller_by_session_and_by_token() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path()).await;
    let session = first_user(&app).await;
    let user = session.user_id().clone();
    let token = Caller::Token {
        user,
        token: TokenId::generate(),
        scopes: bowerbird_core::TokenScope::ALL.iter().copied().collect(),
    };
    for (caller, show) in [(&session, "Severance"), (&token, "Andor")] {
        let (events, callers) = writes(&app, caller, show).await;
        let names: Vec<&str> = events.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(
            names,
            [
                "title.requested",
                "title.scope_updated",
                "title.profile_updated",
                "title.request_canceled",
                "title.profile_updated",
                "title.removed",
                "secret.saved",
                "secret.removed",
            ],
            "{show}"
        );
        let by = json!(caller.to_string());
        for (name, logged_by) in &events {
            assert_eq!(logged_by, &by, "{show}: {name}");
        }
        if caller == &session {
            assert_eq!(
                callers[caller.to_string()],
                json!({"name": "ada", "removed": false}),
                "{callers}"
            );
        }
    }
}
