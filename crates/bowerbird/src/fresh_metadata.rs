//! #866: which sources an install asks at start; one that chose TMDB without a key hears why
//! it cannot from `onboarding_get`. A fresh one asks the relay (`relay_source.rs`).

use bowerbird_core::{CallContext, Caller};
use serde_json::{Value, json};

use crate::folders::Folders;

/// The sources an install's `settings.yaml` names at start, as `system_info` answers them,
/// and the file after.
async fn sources_at_start(saved: &str) -> (Value, Value, String) {
    let dir = tempfile::tempdir().unwrap();
    let folders = Folders::under(dir.path());
    let file = folders.state.join(bowerbird_settings::SETTINGS_FILE);
    std::fs::write(&file, saved).unwrap();
    let app = crate::app_offline(dir.path());
    let caller = Caller::User(bowerbird_core::id::UserId::generate());
    let info = (app.registry)
        .call(CallContext { caller }, "system_info", json!({}))
        .await
        .unwrap();
    let after = std::fs::read_to_string(&file).unwrap();
    (
        info["films_source"].clone(),
        info["shows_source"].clone(),
        after,
    )
}

/// #2590: an install that set `metadata.films` and `metadata.shows` keeps them now that
/// `relay` is the default.
#[tokio::test]
async fn an_install_that_set_its_sources_keeps_them() {
    let (films, shows, _) = sources_at_start("metadata: {films: tmdb, shows: tvdb}\n").await;
    assert_eq!((films, shows), (json!("tmdb"), json!("tvdb")));
}

/// #3027: Radarr's metadata service and Skyhook are gone. An install that saved them starts,
/// and asks the relay for both; the saved words stay as they are.
#[tokio::test]
async fn an_install_that_saved_a_gone_source_starts_on_the_relay() {
    let saved = "metadata: {films: radarr_metadata, shows: skyhook}\n";
    let (films, shows, after) = sources_at_start(saved).await;
    assert_eq!((films, shows), (json!("relay"), json!("relay")));
    assert_eq!(after, saved);
}

#[tokio::test]
async fn onboarding_says_tmdb_has_no_key() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    std::fs::create_dir_all(&state).unwrap();
    std::fs::write(
        state.join(bowerbird_settings::SETTINGS_FILE),
        "metadata: {films: tmdb}\n",
    )
    .unwrap();
    let app = crate::app_in(dir.path());
    let caller = Caller::User(bowerbird_core::id::UserId::generate());
    let state = app
        .registry
        .call(CallContext { caller }, "onboarding_get", json!({}))
        .await
        .unwrap();
    assert_eq!(
        state["metadata"],
        json!("no TMDB API key is set"),
        "{state}"
    );

    let fresh = tempfile::tempdir().unwrap();
    let app = crate::app_in(fresh.path());
    let caller = Caller::User(bowerbird_core::id::UserId::generate());
    let state = app
        .registry
        .call(CallContext { caller }, "onboarding_get", json!({}))
        .await
        .unwrap();
    assert_eq!(
        state["metadata"],
        json!(null),
        "keyless by default: {state}"
    );
}
