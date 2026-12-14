//! #1306: a save of `metadata` or `tmdb` applies at the next call, with no restart.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use bowerbird_core::plugin::{MetadataSource, MetadataSourceName, TitleQuery};
use bowerbird_core::{EventBus, Kind};
use bowerbird_http::testing::{Answer, replay};
use bowerbird_http::{HttpClient, RateLimitKey};
use bowerbird_secrets::{Plaintext, SecretName, Secrets};
use bowerbird_settings::{SavedSettings, Settings};
use bowerbird_store::Store;
use serde_json::{Value, json};

use crate::folders::Folders;

fn save(saved: &SavedSettings, values: Value) {
    let set: BTreeMap<String, Value> = serde_json::from_value(values).unwrap();
    let prepared = saved.prepare(set, Vec::new()).unwrap();
    saved.commit(prepared).unwrap();
    assert!(saved.restart().borrow().is_none(), "no restart");
}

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
    for (name, value) in [("tmdb.one", "first-key"), ("tmdb.two", "second-key")] {
        let name = SecretName::try_new(name).unwrap();
        secrets
            .set_blocking(&name, &Plaintext::new(value.to_owned()))
            .unwrap();
    }
    let sent_keys = Arc::new(Mutex::new(Vec::new()));
    let tmdb = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../bowerbird-tmdb/tests/fixtures/recorded");
    let keys = Arc::clone(&sent_keys);
    let tmdb_url = replay(tmdb, move |call| {
        keys.lock()
            .unwrap()
            .push(call.query.get("api_key").cloned());
        Answer::Recorded(
            "search_tv_severance.json".to_owned(),
            axum::http::StatusCode::OK,
        )
    })
    .await
    .unwrap();
    let mut sources = crate::SourceConstants {
        tmdb_url: Some(tmdb_url),
        ..Default::default()
    };
    sources.skyhook.url = crate::recorded("bowerbird-skyhook", "search_futurama.json").await;
    let mut settings = Settings::load(&folders.state).unwrap();
    let http = HttpClient::new().unwrap();
    let source = crate::metadata_source(
        &mut settings,
        &http,
        &bowerbird_cache::Caches::new(folders.cache.clone()),
        &Store::open(folders.state.join("bowerbird.db"), crate::AREAS).unwrap(),
        &EventBus::default(),
        &secrets,
        sources,
    )
    .unwrap();
    let saved = SavedSettings::new(settings.finish().unwrap());

    save(
        &saved,
        json!({"metadata.shows": "tmdb", "tmdb.api_key": "tmdb.one"}),
    );
    assert_eq!(first_show(source.as_ref(), "severance").await, "Severance");
    save(&saved, json!({"tmdb.api_key": "tmdb.two"}));
    first_show(source.as_ref(), "the office").await;
    assert_eq!(
        *sent_keys.lock().unwrap(),
        [Some("first-key".to_owned()), Some("second-key".to_owned())]
    );

    save(&saved, json!({"metadata.shows": "skyhook"}));
    assert_eq!(first_show(source.as_ref(), "futurama").await, "Futurama");
    assert_eq!(sent_keys.lock().unwrap().len(), 2, "TMDB is not asked");

    // The adopted cap is the lower of the chosen sources': TMDB's while it serves shows.
    let keyless = source.calls_per_minute().unwrap();
    save(
        &saved,
        json!({"metadata.shows": "tmdb", "tmdb.rate_limit": {"calls": "7/m", "burst": 20}}),
    );
    let tmdb_key = RateLimitKey::Metadata(MetadataSourceName::Tmdb);
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while http.rate_limit(&tmdb_key).calls.count() != 7 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the watcher applies the new limit");
    assert_eq!(source.calls_per_minute(), Some(7));
    save(&saved, json!({"metadata.shows": "skyhook"}));
    assert_eq!(source.calls_per_minute(), Some(keyless));
}
