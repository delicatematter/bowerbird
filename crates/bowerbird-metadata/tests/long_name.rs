//! A long name the source finds nothing for is found by its start, at one more call.
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use bowerbird_core::fake::{FakeMetadataSource, LongNameMissingSource};
use bowerbird_core::plugin::{MetadataSource, TitleMetadata};
use bowerbird_core::{CallContext, Caller, EventBus, ExternalIds, Kind, Mode, Registry};
use bowerbird_http::cache::Caches;
use serde_json::{Value, json};

fn show(tvdb_id: u64, name: &str) -> TitleMetadata {
    TitleMetadata {
        ids: ExternalIds {
            tvdb_id: Some(tvdb_id),
            ..ExternalIds::default()
        },
        ..TitleMetadata::new(Kind::Show, name, Some(2019))
    }
}

const LONG: &str = "Night Kitchen with Ada Vale";

#[tokio::test(start_paused = true)]
async fn a_long_name_is_found_by_its_start_and_ranked_exact() {
    let dir = tempfile::tempdir().unwrap();
    let store = bowerbird_titles::testing::store(&dir);
    let libraries = tokio::sync::watch::channel(Arc::new(BTreeMap::new())).1;
    let source = Arc::new(LongNameMissingSource {
        titles: FakeMetadataSource {
            titles: vec![
                show(1, "Night Kitchen"),
                show(2, "Night Kitchen Live"),
                show(3, LONG),
            ],
        },
        ..LongNameMissingSource::default()
    });
    let mut registry = Registry::default();
    let shared: Arc<dyn MetadataSource> = source.clone();
    bowerbird_metadata::register(
        &mut registry,
        &shared,
        &store,
        &EventBus::default(),
        &bowerbird_library::LiveLibrary::new(libraries),
        &Caches::new(dir.path().join("cache")),
        &bowerbird_titles::testing::served(),
        Mode::Active,
        &bowerbird_titles::testing::no_refresh_queue(),
    )
    .unwrap();
    let search = async |name: &str| {
        source.sent.store(0, Ordering::Relaxed);
        let context = CallContext {
            caller: Caller::User(bowerbird_core::id::UserId::generate()),
        };
        let asked = json!({"kind": "show", "name": name});
        let found: Value = registry
            .call(context, "metadata_search", asked)
            .await
            .unwrap();
        let ids: Vec<u64> = (found["titles"].as_array().unwrap().iter())
            .map(|found| found["title"]["ids"]["tvdb_id"].as_u64().unwrap())
            .collect();
        (ids, source.sent.load(Ordering::Relaxed))
    };

    let (ids, calls) = search(LONG).await;
    assert_eq!(ids.first(), Some(&3), "the whole name first: {ids:?}");
    assert_eq!(calls, 2, "the whole name, then its start");

    let (ids, calls) = search("Night Kitchen").await;
    assert_eq!(ids.first(), Some(&1), "{ids:?}");
    assert_eq!(calls, 1, "a name the source answers is asked once");

    let (ids, calls) = search("Quiet Harbor with Nobody At All").await;
    assert!(ids.is_empty(), "{ids:?}");
    assert_eq!(calls, 2, "nothing either way costs one retry");
}
