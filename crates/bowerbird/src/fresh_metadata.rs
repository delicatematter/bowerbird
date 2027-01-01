//! Which sources an install asks at start; one that chose TMDB without a key hears why
//! it cannot from `onboarding_get`. A fresh one asks the relay (`relay_source.rs`).

use bowerbird_core::{CallContext, Caller};
use serde_json::{Value, json};

/// The sources an install's `settings.yaml` names at start, as `system_info` answers them.
async fn sources_at_start(saved: &str) -> (Value, Value) {
    let dir = tempfile::tempdir().unwrap();
    crate::testing::write_settings(dir.path(), saved);
    let app = crate::app_offline(dir.path());
    let caller = Caller::User(bowerbird_core::id::UserId::generate());
    let info = (app.registry)
        .call(CallContext { caller }, "system_info", json!({}))
        .await
        .unwrap();
    (info["films_source"].clone(), info["shows_source"].clone())
}

#[tokio::test]
async fn an_install_that_set_its_sources_keeps_them() {
    let (films, shows) = sources_at_start("metadata: {films: tmdb, shows: tvdb}\n").await;
    assert_eq!((films, shows), (json!("tmdb"), json!("tvdb")));
}

#[tokio::test]
async fn onboarding_says_tmdb_has_no_key() {
    let dir = tempfile::tempdir().unwrap();
    crate::testing::write_settings(dir.path(), "metadata: {films: tmdb}\n");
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
