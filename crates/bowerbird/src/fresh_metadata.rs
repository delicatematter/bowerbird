//! #866: an instance looks Titles up with no key; one that chose TMDB without a key hears why
//! it cannot from `onboarding_get`. A fresh one asks the relay (`relay_source.rs`).

use bowerbird_core::plugin::TitleQuery;
use bowerbird_core::{CallContext, Caller, EventBus, Kind};
use bowerbird_http::HttpClient;
use bowerbird_secrets::Secrets;
use bowerbird_settings::Settings;
use bowerbird_store::Store;
use serde_json::json;

use crate::folders::Folders;

/// #2590: an install that set `metadata.films` and `metadata.shows` keeps them now that
/// `relay` is the default.
#[tokio::test]
async fn an_install_that_set_its_sources_keeps_them() {
    let dir = tempfile::tempdir().unwrap();
    let folders = Folders::under(dir.path());
    std::fs::write(
        folders.state.join(bowerbird_settings::SETTINGS_FILE),
        "metadata: {films: radarr_metadata, shows: skyhook}\n",
    )
    .unwrap();
    let mut settings = Settings::load(&folders.state).unwrap();
    let secrets = Secrets::open(&folders.key, &folders.secrets).unwrap();
    let store = Store::open(folders.state.join("bowerbird.db"), crate::AREAS).unwrap();
    let mut sources = crate::SourceConstants {
        // The discard port: a call to the relay is refused at once.
        project_relay: Some("http://127.0.0.1:9".to_owned()),
        ..Default::default()
    };
    sources.radarr.url =
        crate::recorded("bowerbird-radarr-metadata", "search_dune_2021.json").await;
    sources.skyhook.url = crate::recorded("bowerbird-skyhook", "search_futurama.json").await;
    let (source, _, _) = crate::metadata_source(
        &mut settings,
        &HttpClient::new().unwrap(),
        &bowerbird_cache::Caches::new(folders.cache.clone()),
        &store,
        &EventBus::default(),
        &secrets,
        sources,
        bowerbird_http::InstallId::parse("made-up-install").unwrap(),
    )
    .unwrap();

    assert!(source.unusable().is_none(), "{:?}", source.unusable());
    let search = |kind, name: &str, year| TitleQuery {
        kind,
        name: name.into(),
        year,
    };
    let films = source
        .search(&search(Kind::Film, "Dune", Some(2021)))
        .await
        .unwrap();
    assert_eq!(films[0].name, "Dune");
    let shows = source
        .search(&search(Kind::Show, "Futurama", None))
        .await
        .unwrap();
    assert_eq!(shows[0].name, "Futurama");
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
