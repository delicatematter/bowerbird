//! #653: an operation that changes a Want, a Title or a Secret logs an Event naming its
//! Caller, signed in through a Session or a Token alike.

use std::path::Path;

use bowerbird_core::id::TokenId;
use bowerbird_core::{CallContext, Caller};
use serde_json::{Value, json};

async fn start(dir: &Path) -> crate::App {
    crate::onboarding_steps::app_with_a_media_path(dir).await
}

async fn call(app: &crate::App, caller: &Caller, name: &str, input: Value) -> Value {
    let context = CallContext {
        caller: caller.clone(),
    };
    app.registry
        .call(context, name, input)
        .await
        .unwrap_or_else(|error| panic!("{name}: {error:?}"))
}

async fn signed_in(app: &crate::App) -> Caller {
    let email = "ada@example.com".parse().expect("email");
    let session = app
        .auth
        .setup(email, None, "secret".into())
        .await
        .expect("setup")
        .expect("no user yet");
    app.auth
        .verify(&session)
        .await
        .expect("verify")
        .expect("signed in")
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
        "want_add",
        json!({"kind": "show", "name": show, "profile_id": "1080p-compressed"}),
    )
    .await;
    let (want_id, title_id) = (want["id"].clone(), want["title"]["id"].clone());
    let scope = json!({"selection": {"seasons": [1]}, "future": false});
    call(
        app,
        caller,
        "want_rescope",
        json!({"want_id": want_id, "scope": scope}),
    )
    .await;
    call(
        app,
        caller,
        "want_set",
        json!({"want_id": want_id, "profile_id": "any"}),
    )
    .await;
    call(app, caller, "want_cancel", json!({"want_id": want_id})).await;
    call(
        app,
        caller,
        "title_set",
        json!({"title_id": title_id, "profile_id": "1080p-compressed"}),
    )
    .await;
    call(app, caller, "title_remove", json!({"title_id": title_id})).await;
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
    let session = signed_in(&app).await;
    let user = session.user_id().clone();
    let token = Caller::Token {
        user,
        token: TokenId::generate(),
    };
    for (caller, show) in [(&session, "Severance"), (&token, "Andor")] {
        let (events, callers) = writes(&app, caller, show).await;
        let names: Vec<&str> = events.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(
            names,
            [
                "want_added",
                "want_rescoped",
                "want_changed",
                "want_canceled",
                "want_changed",
                "title_removed",
                "secret_saved",
                "secret_removed",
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
