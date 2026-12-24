//! Each user's New Want Profile through the operations: set only by new_want_profile_set,
//! used by a title_create that names none.

use std::path::Path;

use bowerbird_core::id::UserId;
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
        json!({"email": email, "password": "secret horse"}),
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
    call(app, caller, "title_create", input).await
}

fn profile_of(want: &Value) -> &str {
    want["title"]["profile_id"].as_str().expect("profile_id")
}

/// The Profile a first Want starts on.
#[tokio::test]
async fn a_first_want_starts_on_2160p_compressed() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path()).await;
    let ada = first_user(&app).await;
    let want = add(&app, &ada, "Made Up One", None).await;
    assert_eq!(profile_of(&want), "2160p-compressed");
}

/// A user who never chose one keeps the default Profile when it is renamed.
#[tokio::test]
async fn a_rename_of_the_default_profile_is_followed_by_a_user_who_chose_none() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path()).await;
    let ada = first_user(&app).await;
    let big = json!({"kind": "profile", "id": "big", "renamed_from": "2160p-compressed",
        "item": {"levels": [{"resolution": "2160p"}]}});
    let saved = call(&app, &ada, "settings_save", json!({"config": [big]})).await;
    assert_eq!(saved["errors"], json!([]), "{saved}");
    assert_eq!(preferred(&app, &ada).await, "big");
}

/// An ask naming a Profile gets it and leaves the default; only Make default moves it.
#[tokio::test]
async fn each_user_starts_on_4k_and_only_make_default_moves_it() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path()).await;
    let ada = first_user(&app).await;
    let bob = user(&app, &ada, "bob@example.com").await;
    assert_eq!(preferred(&app, &ada).await, "2160p-compressed");
    assert_eq!(
        profile_of(&add(&app, &ada, "Made Up One", None).await),
        "2160p-compressed"
    );

    let adas = add(&app, &ada, "Made Up Two", Some("1080p-compressed")).await;
    assert_eq!(profile_of(&adas), "1080p-compressed");
    let bobs = add(&app, &bob, "Made Up Three", Some("any")).await;
    assert_eq!(preferred(&app, &ada).await, "2160p-compressed");
    assert_eq!(preferred(&app, &bob).await, "2160p-compressed");
    assert_eq!(
        profile_of(&add(&app, &ada, "Made Up Four", None).await),
        "2160p-compressed"
    );

    let set = json!({"profile_id": "1080p-compressed"});
    call(&app, &ada, "new_want_profile_set", set).await;
    assert_eq!(
        profile_of(&add(&app, &ada, "Made Up Five", None).await),
        "1080p-compressed"
    );
    assert_eq!(preferred(&app, &bob).await, "2160p-compressed");

    // Changing an existing Want or Title is not a pick for the next one.
    let title_id = bobs["title"]["id"].clone();
    call(
        &app,
        &bob,
        "title_set_profile",
        json!({"title_id": title_id, "profile_id": "1080p-compressed"}),
    )
    .await;
    call(
        &app,
        &ada,
        "title_set_profile",
        json!({"title_id": title_id, "profile_id": "2160p-lossless"}),
    )
    .await;
    assert_eq!(preferred(&app, &ada).await, "1080p-compressed");
    assert_eq!(preferred(&app, &bob).await, "2160p-compressed");
}

#[tokio::test]
async fn a_deleted_new_want_profile_falls_back_to_4k() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path()).await;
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
    call(
        &app,
        &ada,
        "new_want_profile_set",
        json!({"profile_id": "small"}),
    )
    .await;
    assert_eq!(preferred(&app, &ada).await, "small");

    let saved = call(
        &app,
        &ada,
        "settings_save",
        json!({"config": [{"kind": "profile", "id": "small", "item": null}]}),
    )
    .await;
    assert_eq!(saved["errors"], json!([]), "{saved}");
    assert_eq!(preferred(&app, &ada).await, "2160p-compressed");
    assert_eq!(
        profile_of(&add(&app, &ada, "Brazil", None).await),
        "2160p-compressed"
    );
}

/// Making a Profile the default sets the caller's own New Want Profile, which a new
/// Want then takes; another user keeps theirs, and an unknown Profile is refused.
#[tokio::test]
async fn new_want_profile_set_moves_only_the_callers_default() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path()).await;
    let ada = first_user(&app).await;
    let carol = user(&app, &ada, "carol@example.com").await;
    let set = json!({"profile_id": "2160p-lossless"});
    let answer = call(&app, &ada, "new_want_profile_set", set.clone()).await;
    assert_eq!(answer["new_want_profile_id"], "2160p-lossless");
    assert_eq!(
        answer["change"],
        "New Want Profile 2160p-compressed → 2160p-lossless"
    );
    let again = call(&app, &ada, "new_want_profile_set", set).await;
    assert_eq!(again["change"], Value::Null);
    assert_eq!(preferred(&app, &ada).await, "2160p-lossless");
    assert_eq!(preferred(&app, &carol).await, "2160p-compressed");
    assert_eq!(
        profile_of(&add(&app, &ada, "Alien", None).await),
        "2160p-lossless"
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
    assert_eq!(preferred(&app, &ada).await, "2160p-lossless");
}

/// Profile_list counts the Titles that have each Profile; a removed one is not counted.
#[tokio::test]
async fn profile_list_counts_each_profiles_titles() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path()).await;
    let ada = first_user(&app).await;
    let titles = async || call(&app, &ada, "profile_list", json!({})).await["titles"].clone();
    assert_eq!(titles().await, json!({}));
    add(&app, &ada, "Alien", Some("1080p-compressed")).await;
    let brazil = add(&app, &ada, "Brazil", Some("1080p-compressed")).await;
    add(&app, &ada, "Heat", Some("2160p-compressed")).await;
    assert_eq!(
        titles().await,
        json!({"1080p-compressed": 2, "2160p-compressed": 1})
    );
    call(
        &app,
        &ada,
        "title_cancel",
        json!({"title_id": brazil["title"]["id"]}),
    )
    .await;
    let title_id = brazil["title"]["id"].clone();
    call(&app, &ada, "title_delete", json!({"title_id": title_id})).await;
    assert_eq!(
        titles().await,
        json!({"1080p-compressed": 1, "2160p-compressed": 1})
    );
}

/// The shipped Profiles, by name.
#[tokio::test]
async fn a_new_install_lists_every_shipped_profile() {
    let dir = tempfile::tempdir().expect("temp dir");
    let app = start(dir.path()).await;
    let ada = first_user(&app).await;
    let listed = call(&app, &ada, "profile_list", json!({})).await;
    let ids: Vec<&str> = (listed["profiles"].as_array().expect("profiles").iter())
        .map(|profile| profile["id"].as_str().expect("id"))
        .collect();
    assert_eq!(
        ids,
        [
            "1080p-compressed",
            "1080p-lossless",
            "2160p-compressed",
            "2160p-lossless",
            "any"
        ]
    );
}
