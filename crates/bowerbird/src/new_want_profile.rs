//! Each user's New Want Profile through the operations: set by the Profile their
//! want_add names, used by one that names none.

use std::path::Path;

use bowerbird_core::id::UserId;
use bowerbird_core::{CallContext, Caller};
use serde_json::{Value, json};

fn start(dir: &Path) -> crate::App {
    crate::app_in(dir)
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

/// The first user, signed in through setup: user_add needs a signed-in caller.
async fn first_user(app: &crate::App) -> Caller {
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

async fn user(app: &crate::App, by: &Caller, email: &str) -> Caller {
    let user = call(
        app,
        by,
        "user_add",
        json!({"email": email, "password": "secret"}),
    )
    .await;
    let id: UserId = serde_json::from_value(user["id"].clone()).expect("user id");
    Caller::User(id)
}

async fn preferred(app: &crate::App, caller: &Caller) -> String {
    let listed = call(app, caller, "profile_list", json!({})).await;
    listed["new_want_profile_id"]
        .as_str()
        .expect("new_want_profile_id")
        .to_owned()
}

/// Adds a film, naming `profile` when given.
async fn add(app: &crate::App, caller: &Caller, name: &str, profile: Option<&str>) -> Value {
    let mut input = json!({"kind": "film", "name": name});
    if let Some(profile) = profile {
        input["profile_id"] = json!(profile);
    }
    call(app, caller, "want_add", input).await
}

fn profile_of(want: &Value) -> &str {
    want["title"]["profile_id"].as_str().expect("profile_id")
}

#[tokio::test]
async fn each_user_starts_on_4k_then_their_own_last_pick() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path());
    let ada = first_user(&app).await;
    let bob = user(&app, &ada, "bob@example.com").await;
    assert_eq!(preferred(&app, &ada).await, "4k-preferred");

    add(&app, &ada, "Alien", Some("1080p")).await;
    let bobs = add(&app, &bob, "Brazil", Some("any")).await;
    assert_eq!(preferred(&app, &ada).await, "1080p");
    assert_eq!(preferred(&app, &bob).await, "any");
    assert_eq!(profile_of(&add(&app, &ada, "Cube", None).await), "1080p");
    assert_eq!(profile_of(&add(&app, &bob, "Dune", None).await), "any");

    // Changing an existing Want or Title is not a pick for the next one.
    let want_id = bobs["id"].clone();
    call(
        &app,
        &bob,
        "want_set",
        json!({"want_id": want_id, "profile_id": "4k-bluray"}),
    )
    .await;
    let title_id = bobs["title"]["id"].clone();
    call(
        &app,
        &ada,
        "title_set",
        json!({"title_id": title_id, "profile_id": "4k-bluray"}),
    )
    .await;
    assert_eq!(preferred(&app, &ada).await, "1080p");
    assert_eq!(preferred(&app, &bob).await, "any");
}

#[tokio::test]
async fn a_deleted_new_want_profile_falls_back_to_4k() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path());
    let ada = first_user(&app).await;
    let small = json!({"levels": [{"resolution": "720p"}]});
    let saved = call(
        &app,
        &ada,
        "settings_save",
        json!({"config": [{"kind": "profile", "id": "small", "item": small}]}),
    )
    .await;
    assert_eq!(saved["errors"], json!([]), "{saved}");
    add(&app, &ada, "Alien", Some("small")).await;
    assert_eq!(preferred(&app, &ada).await, "small");

    let saved = call(
        &app,
        &ada,
        "settings_save",
        json!({"config": [{"kind": "profile", "id": "small", "item": null}]}),
    )
    .await;
    assert_eq!(saved["errors"], json!([]), "{saved}");
    assert_eq!(preferred(&app, &ada).await, "4k-preferred");
    assert_eq!(
        profile_of(&add(&app, &ada, "Brazil", None).await),
        "4k-preferred"
    );
}

/// #1803: making a Profile the default sets the caller's own New Want Profile, which a new
/// Want then takes; another user keeps theirs, and an unknown Profile is refused.
#[tokio::test]
async fn new_want_profile_set_moves_only_the_callers_default() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path());
    let ada = first_user(&app).await;
    let carol = user(&app, &ada, "carol@example.com").await;
    let set = json!({"profile_id": "4k-bluray"});
    let answer = call(&app, &ada, "new_want_profile_set", set.clone()).await;
    assert_eq!(answer["new_want_profile_id"], "4k-bluray");
    assert_eq!(
        answer["change"],
        "New Want Profile 4k-preferred → 4k-bluray"
    );
    let again = call(&app, &ada, "new_want_profile_set", set).await;
    assert_eq!(again["change"], Value::Null);
    assert_eq!(preferred(&app, &ada).await, "4k-bluray");
    assert_eq!(preferred(&app, &carol).await, "4k-preferred");
    assert_eq!(
        profile_of(&add(&app, &ada, "Alien", None).await),
        "4k-bluray"
    );

    let context = CallContext {
        caller: ada.clone(),
    };
    let refused = app
        .registry
        .call(
            context,
            "new_want_profile_set",
            json!({"profile_id": "made-up"}),
        )
        .await;
    assert!(refused.is_err(), "{refused:?}");
    assert_eq!(preferred(&app, &ada).await, "4k-bluray");
}

/// #655: profile_list counts the Titles that have each Profile; a removed one is not counted.
#[tokio::test]
async fn profile_list_counts_each_profiles_titles() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path());
    let ada = first_user(&app).await;
    let titles = async || call(&app, &ada, "profile_list", json!({})).await["titles"].clone();
    assert_eq!(titles().await, json!({}));
    add(&app, &ada, "Alien", Some("1080p")).await;
    let brazil = add(&app, &ada, "Brazil", Some("1080p")).await;
    add(&app, &ada, "Heat", Some("4k-preferred")).await;
    assert_eq!(titles().await, json!({"1080p": 2, "4k-preferred": 1}));
    call(&app, &ada, "want_cancel", json!({"want_id": brazil["id"]})).await;
    let title_id = brazil["title"]["id"].clone();
    call(&app, &ada, "title_remove", json!({"title_id": title_id})).await;
    assert_eq!(titles().await, json!({"1080p": 1, "4k-preferred": 1}));
}

/// #1078: `4k` is listed with the other built-in Profiles.
#[tokio::test]
async fn profile_list_lists_every_builtin_profile() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path());
    let ada = first_user(&app).await;
    let listed = call(&app, &ada, "profile_list", json!({})).await;
    let ids: Vec<&str> = (listed["profiles"].as_array().expect("profiles").iter())
        .map(|profile| profile["id"].as_str().expect("id"))
        .collect();
    assert_eq!(
        ids,
        [
            "1080p",
            "1080p-bluray",
            "4k",
            "4k-bluray",
            "4k-preferred",
            "any"
        ]
    );
}
