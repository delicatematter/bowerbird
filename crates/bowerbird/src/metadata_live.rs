//! #1306: a save of `metadata` or `tmdb` applies at the next call, with no restart.

use std::sync::{Arc, Mutex};

use bowerbird_core::plugin::{MetadataSource, MetadataSourceName, TitleQuery};
use bowerbird_core::store::Store;
use bowerbird_core::{EventBus, Kind};
use bowerbird_http::testing::{Answer, replay};
use bowerbird_http::{HttpClient, RateLimitKey};
use bowerbird_secrets::{Plaintext, SecretName, Secrets};
use bowerbird_settings::testing::save;
use bowerbird_settings::{SavedSettings, Settings};
use serde_json::json;

use crate::folders::Folders;

async fn first_show(source: &dyn MetadataSource, name: &str) -> String {
    let query = TitleQuery {
        kind: Kind::Show,
        name: name.to_owned(),
        year: None,
    };
    let found = source.search(&query).await.unwrap();
    found[0].name.clone()
}

#[tokio::test]
async fn the_source_choice_and_tmdb_apply_at_the_next_call() {
    let dir = tempfile::tempdir().unwrap();
    let folders = Folders::under(dir.path());
    let secrets = Secrets::open(&folders.key, &folders.secrets).unwrap();
    let keys = [
        ("tmdb.one", "first-key"),
        ("tmdb.two", "second-key"),
        ("tvdb.key", bowerbird_metadata::tvdb::testing::KEY),
    ];
    for (name, value) in keys {
        let name = SecretName::try_new(name).unwrap();
        secrets
            .set_blocking(&name, &Plaintext::new(value.to_owned()))
            .unwrap();
    }
    let sent_keys = Arc::new(Mutex::new(Vec::new()));
    let tmdb = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../bowerbird-metadata/tests/fixtures/tmdb");
    let keys = Arc::clone(&sent_keys);
    let tmdb_url = replay(tmdb, move |call| {
        keys.lock()
            .unwrap()
            .push(call.query.get("api_key").cloned());
        Answer::Recorded(
            "search_tv_tin_compass.json".to_owned(),
            axum::http::StatusCode::OK,
        )
    })
    .await
    .unwrap();
    let sources = crate::SourceConstants {
        tmdb_url: Some(tmdb_url),
        tvdb_url: Some(bowerbird_metadata::tvdb::testing::serve().await),
        // The discard port: nothing here may reach the real relay.
        project_relay: Some("http://127.0.0.1:9".to_owned()),
        ..Default::default()
    };
    let mut settings = Settings::load(&folders.state).unwrap();
    let http = HttpClient::new().unwrap();
    let (source, _, _) = crate::metadata_source(
        &mut settings,
        &http,
        &bowerbird_http::cache::Caches::new(folders.cache.clone()),
        &Store::open(folders.state.join("bowerbird.db"), crate::AREAS).unwrap(),
        &EventBus::default(),
        &secrets,
        sources,
        bowerbird_http::InstallId::parse("made-up-install").unwrap(),
    )
    .unwrap();
    let saved = SavedSettings::new(settings.finish().unwrap());

    save(
        &saved,
        json!({"metadata.shows": "tmdb", "tmdb.api_key": "tmdb.one"}),
    );
    assert_eq!(
        first_show(source.as_ref(), "tin compass").await,
        "Tin Compass"
    );
    save(&saved, json!({"tmdb.api_key": "tmdb.two"}));
    first_show(source.as_ref(), "the ledger").await;
    assert_eq!(
        *sent_keys.lock().unwrap(),
        [Some("first-key".to_owned()), Some("second-key".to_owned())]
    );

    save(
        &saved,
        json!({"metadata.shows": "tvdb", "tvdb.api_key": "tvdb.key"}),
    );
    let show = first_show(source.as_ref(), "harbor lights").await;
    assert_eq!(show, "Harbor Lights");
    assert_eq!(sent_keys.lock().unwrap().len(), 2, "TMDB is not asked");

    // The adopted cap is the lower of the chosen sources': TMDB's while it serves shows.
    let before = source.calls_allowed().unwrap();
    save(
        &saved,
        json!({"metadata.shows": "tmdb", "tmdb.rate_limit": {"calls": "7/m", "at_once": 20}}),
    );
    let tmdb_key = RateLimitKey::Metadata(MetadataSourceName::Tmdb);
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while http.rate_limit(&tmdb_key).calls.count() != 7 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the watcher applies the new limit");
    assert_eq!(source.calls_allowed(), Some("7/m".parse().unwrap()));
    save(&saved, json!({"metadata.shows": "tvdb"}));
    assert_eq!(source.calls_allowed(), Some(before));
}
