//! BEHAVIORS.md 8.14, #1901: after a change of match, what the Want shows of its searches
//! and what Pick release lists are the new entry's, and the new entry is searched at once.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

mod common;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use bowerbird_core::fake::{FakeFeed, FakeMetadataSource};
use bowerbird_core::id::{IndexerId, TitleId, UserId};
use bowerbird_core::plugin::{IndexerProtocol, PartMetadata, ReleaseDates, TitleMetadata};
use bowerbird_core::{CallContext, Caller, ExternalIds, Kind, Mode, Registry, Release};
use bowerbird_engine::{Engine, EngineSettings, Plugins};
use bowerbird_rules::Profiles;
use common::{World, now};
use serde_json::{Value, json};

const MINUTE: i64 = 60;
/// The namesake a person added by mistake.
const WRONG: u64 = 800_001;
/// The film they meant.
const RIGHT: u64 = 800_002;
/// Meets no Level of `hd`: every search misses.
const LOW: &str = "Larkspur.2020.720p.WEB-DL-GROUP";

fn profiles() -> Profiles {
    common::profiles(json!({"hd": {
        "levels": [{ "resolution": "1080p" }],
        "choose_after": "0s",
    }}))
}

fn larkspur(year: u16, tmdb_id: u64) -> TitleMetadata {
    TitleMetadata {
        kind: Kind::Film,
        status: None,
        name: "Larkspur".into(),
        year: Some(year),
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
        poster: None,
        aliases: Vec::new(),
        original_name: None,
        overview: None,
        facts: Default::default(),
        orders: Vec::new(),
    }
}

struct Harness {
    world: World,
    tracker: Arc<FakeFeed>,
    /// Off, the worker has no Tracker and searches nothing.
    tracking: Arc<AtomicBool>,
    engine: Engine,
    registry: Registry,
}

impl Harness {
    fn new(settings: impl FnOnce(EngineSettings) -> EngineSettings) -> Self {
        let world = World::new();
        let tracker = FakeFeed::new(false);
        tracker.find(vec![Release {
            bytes: None,
            ..common::release_from("tracker", LOW)
        }]);
        let source = Arc::new(FakeMetadataSource {
            titles: vec![larkspur(1987, WRONG), larkspur(2020, RIGHT)],
        });
        let tracking = Arc::new(AtomicBool::new(true));
        let (on, found) = (tracking.clone(), tracker.clone());
        let plugins = Plugins {
            metadata_source: source.clone(),
            indexers: Arc::new(move || {
                let mut all: BTreeMap<IndexerId, Arc<dyn IndexerProtocol>> = BTreeMap::new();
                if on.load(Ordering::Relaxed) {
                    all.insert(IndexerId::new("tracker"), found.clone());
                }
                all
            }),
            profiles: profiles(),
            ..world.plugins()
        };
        let engine = world.engine(settings(world.settings()), plugins);
        let mut registry = world.registry_with(&profiles(), &engine);
        bowerbird_metadata::register(
            &mut registry,
            &(source as Arc<dyn bowerbird_core::plugin::MetadataSource>),
            &world.store,
            &world.bus,
            &world.library_config,
            &bowerbird_cache::Caches::new("cache".into()),
            &bowerbird_wants::testing::served(),
            Mode::Active,
        )
        .unwrap();
        Self {
            world,
            tracker,
            tracking,
            engine,
            registry,
        }
    }

    async fn call(&self, name: &str, input: Value) -> Value {
        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        self.registry.call(context, name, input).await.unwrap()
    }

    /// The wrong Larkspur, added and matched.
    async fn add_wrong(&self) -> (Value, Value) {
        let input = json!({
            "kind": "film", "name": "Larkspur", "year": 1987, "ids": {"tmdb_id": WRONG},
            "profile_id": "hd",
        });
        let added = self.call("want_add", input).await;
        (added["id"].clone(), added["title"]["id"].clone())
    }

    async fn run(&self, at: i64) {
        self.engine.pace_at(at).await;
        self.engine.tick_at(at).await.unwrap();
    }

    /// The Want's searched time and what its last searches saw, as its page reads them.
    async fn searched(&self, want_id: &Value) -> (Value, Value) {
        let got = self.call("want_get", json!({ "want_id": want_id })).await;
        (
            got["want"]["searched_at"].clone(),
            got["want"]["missed"].clone(),
        )
    }

    async fn list(&self, title_id: &Value) {
        self.call("release_list", json!({ "title_id": title_id }))
            .await;
    }
}

/// Mutation: `rematch` keeps `searched_at`: the time stays. `missed` reads Parts not
/// searched since: the old miss stays. `ListOf::is` by title id alone: the list after the
/// change asks no Tracker. `rematch` sets no `asked`: no search after the change. `fold`
/// ignores `matched_at`: the new search folds into the old one's Job.
#[tokio::test(start_paused = true)]
async fn a_change_of_match_drops_the_old_searches_and_searches_again() {
    let h = Harness::new(|settings| settings);
    let (want_id, title_id) = h.add_wrong().await;
    let start = now();
    h.run(start).await;
    let (searched_at, missed) = h.searched(&want_id).await;
    assert!(searched_at.is_string(), "the wrong film was searched");
    assert_eq!(missed.as_array().unwrap().len(), 1, "{missed:#}");
    h.list(&title_id).await;
    assert_eq!(h.tracker.searches(), 2);
    // A minute before the change: not in the same second, and too recent for the backlog
    // search.
    let before = bowerbird_core::date::timestamp(start - MINUTE);
    h.world
        .store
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
        "title_refresh",
        json!({ "title_id": title_id, "tmdb_id": RIGHT }),
    )
    .await;

    assert_eq!(
        h.searched(&want_id).await,
        (Value::Null, json!([])),
        "nothing of the wrong film's search"
    );
    h.list(&title_id).await;
    assert_eq!(h.tracker.searches(), 3, "the list asks the Trackers again");
    h.run(start + MINUTE).await;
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
/// Mutation: `wakes_worker` leaves out `TitleChanged`: no search in time.
#[tokio::test]
async fn a_change_of_match_wakes_the_worker() {
    let h = Harness::new(|settings| EngineSettings {
        poll_interval_seconds: 3600,
        ..settings
    });
    h.tracking.store(false, Ordering::Relaxed);
    let (_, title_id) = h.add_wrong().await;
    // A try for a Title that is not there: a round sweeps it, so its going shows the
    // first round has run.
    let attempts = || {
        h.world.store.call(|c| {
            Ok(
                c.query_row("SELECT COUNT(*) FROM match_attempt", [], |row| {
                    row.get::<_, i64>(0)
                })?,
            )
        })
    };
    h.world
        .store
        .call(|c| {
            bowerbird_metadata::record_attempt(c, &TitleId::generate(), "", &[], true, 0, None)
        })
        .await
        .unwrap();
    h.engine.start();
    tokio::time::timeout(Duration::from_secs(5), async {
        let mut every = tokio::time::interval(Duration::from_millis(20));
        while attempts().await.unwrap() > 0 {
            every.tick().await;
        }
    })
    .await
    .expect("the first round");
    h.tracking.store(true, Ordering::Relaxed);

    h.call(
        "title_refresh",
        json!({ "title_id": title_id, "tmdb_id": RIGHT }),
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
