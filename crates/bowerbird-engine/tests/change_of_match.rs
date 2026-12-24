//! BEHAVIORS.md 8.14: after a change of match, what the Want shows of its searches
//! and what Pick Release lists are the new entry's, and the new entry is searched at once.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use crate::common;

use std::collections::BTreeMap;
use std::ops::Deref;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use bowerbird_core::fake::{FakeFeed, FakeMetadataSource};
use bowerbird_core::id::IndexerId;
use bowerbird_core::plugin::{IndexerProtocol, PartMetadata, ReleaseDates, TitleMetadata};
use bowerbird_core::{ExternalIds, Kind, Mode, Registry};
use bowerbird_engine::EngineSettings;
use common::{Rig, World, hd, now, unsized_release};
use serde_json::{Value, json};

const MINUTE: i64 = 60;
/// The namesake a person added by mistake.
const WRONG: u64 = 800_001;
/// The film they meant.
const RIGHT: u64 = 800_002;
/// Meets no Level of `hd`: every search misses.
const LOW: &str = "Larkspur.2020.720p.WEB-DL-GROUP";

fn larkspur(year: u16, tmdb_id: u64) -> TitleMetadata {
    TitleMetadata {
        ids: ExternalIds {
            tmdb_id: Some(tmdb_id),
            ..ExternalIds::default()
        },
        parts: vec![PartMetadata {
            release_dates: ReleaseDates {
                digital: Some("2020-05-01".into()),
                ..ReleaseDates::default()
            },
            ..PartMetadata::default()
        }],
        ..TitleMetadata::new(Kind::Film, "Larkspur", Some(year))
    }
}

struct Harness {
    rig: Rig,
    tracker: Arc<FakeFeed>,
    /// Off, the worker has no Tracker and searches nothing.
    tracking: Arc<AtomicBool>,
    registry: Registry,
}

impl Deref for Harness {
    type Target = Rig;

    fn deref(&self) -> &Rig {
        &self.rig
    }
}

impl Harness {
    fn new(settings: impl FnOnce(EngineSettings) -> EngineSettings) -> Self {
        let world = World::new();
        let tracker = FakeFeed::new(false);
        tracker.find(vec![unsized_release(LOW)]);
        let tracking = Arc::new(AtomicBool::new(true));
        let (on, found) = (tracking.clone(), tracker.clone());
        let settings = settings(world.settings());
        let rig = Rig::with_settings(world, settings, hd(), |plugins| {
            plugins.metadata_source = Arc::new(FakeMetadataSource {
                titles: vec![larkspur(1987, WRONG), larkspur(2020, RIGHT)],
            });
            plugins.indexers = Arc::new(move || {
                let mut all: BTreeMap<IndexerId, Arc<dyn IndexerProtocol>> = BTreeMap::new();
                if on.load(Ordering::Relaxed) {
                    all.insert(IndexerId::new("tracker"), found.clone());
                }
                all
            });
        });
        let mut registry = rig.registry();
        bowerbird_metadata::register(
            &mut registry,
            &rig.plugins.metadata_source,
            &rig.store,
            &rig.bus,
            &rig.library_config,
            &bowerbird_http::cache::Caches::new(rig.path("cache")),
            &bowerbird_wants::testing::served(),
            Mode::Active,
            &bowerbird_wants::testing::no_refresh_queue(),
        )
        .unwrap();
        Self {
            rig,
            tracker,
            tracking,
            registry,
        }
    }

    async fn call(&self, name: &str, input: Value) -> Value {
        common::call(&self.registry, name, input).await
    }

    /// The wrong Larkspur, added and matched.
    async fn add_wrong(&self) -> (Value, Value) {
        let input = json!({
            "kind": "film", "name": "Larkspur", "year": 1987, "ids": {"tmdb_id": WRONG},
            "profile_id": "hd",
        });
        let added = self.call("title_create", input).await;
        (added["id"].clone(), added["title"]["id"].clone())
    }

    /// The Want's searched time and what its last searches saw, as its page reads them.
    async fn searched(&self, want_id: &Value) -> (Value, Value) {
        let got = self.call("title_read", json!({ "want_id": want_id })).await;
        (
            got["want"]["searched_at"].clone(),
            got["want"]["missed"].clone(),
        )
    }

    async fn list(&self, title_id: &Value) {
        self.call("title_list_releases", json!({ "title_id": title_id }))
            .await;
    }
}

#[tokio::test(start_paused = true)]
async fn a_change_of_match_drops_the_old_searches_and_searches_again() {
    let h = Harness::new(|settings| settings);
    let (want_id, title_id) = h.add_wrong().await;
    let start = now();
    h.pace(start).await;
    let (searched_at, missed) = h.searched(&want_id).await;
    assert!(searched_at.is_string(), "the wrong film was searched");
    assert_eq!(missed.as_array().unwrap().len(), 1, "{missed:#}");
    h.list(&title_id).await;
    assert_eq!(h.tracker.searches(), 2);
    // A minute before the change: not in the same second.
    let before = bowerbird_core::date::timestamp(start - MINUTE);
    h.store
        .call(move |c| {
            c.execute(
                "UPDATE job SET body = json_set(body, '$.updated_at', ?1)",
                [before],
            )?;
            Ok(())
        })
        .await
        .unwrap();

    h.call(
        "title_update",
        json!({ "title_id": title_id, "match_ids": { "tmdb_id": RIGHT } }),
    )
    .await;

    assert_eq!(
        h.searched(&want_id).await,
        (Value::Null, json!([])),
        "nothing of the wrong film's search"
    );
    h.list(&title_id).await;
    assert_eq!(h.tracker.searches(), 3, "the list asks the Trackers again");
    h.pace(start + MINUTE).await;
    assert_eq!(h.tracker.searches(), 4, "searched at once, as a new Want");
    let (searched_at, missed) = h.searched(&want_id).await;
    assert!(searched_at.is_string());
    assert_eq!(missed.as_array().unwrap().len(), 1, "{missed:#}");
    let jobs = h.call("job_list", json!({ "want_id": want_id })).await;
    assert_eq!(
        jobs["total"], 2,
        "the wrong film's Job stays in History: {jobs:#}"
    );
}

/// The poll is an hour, so only a wake searches before the next one. No Tracker until the
/// change, so the first round spends no search the pacer would count.
#[tokio::test(start_paused = true)]
async fn a_change_of_match_wakes_the_worker() {
    let h = Harness::new(|settings| EngineSettings {
        poll_interval_seconds: 3600,
        ..settings
    });
    h.tracking.store(false, Ordering::Relaxed);
    let (_, title_id) = h.add_wrong().await;
    h.engine.start();
    // One list before the first round, one at its end, after it matched the Want. Waiting on
    // less, such as the match-attempt sweep, lets title_update meet an unmatched Want.
    tokio::time::timeout(Duration::from_secs(5), async {
        let mut every = tokio::time::interval(Duration::from_millis(20));
        while h.client.list_calls() < 2 {
            every.tick().await;
        }
    })
    .await
    .expect("the first round");
    h.tracking.store(true, Ordering::Relaxed);

    h.call(
        "title_update",
        json!({ "title_id": title_id, "match_ids": { "tmdb_id": RIGHT } }),
    )
    .await;

    tokio::time::timeout(Duration::from_secs(5), async {
        let mut every = tokio::time::interval(Duration::from_millis(20));
        while h.tracker.searches() == 0 {
            every.tick().await;
        }
    })
    .await
    .expect("searched before the next poll");
}
