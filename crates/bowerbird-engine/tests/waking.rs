//! A person's act wakes the worker rather than waiting for its poll.
#![allow(clippy::unwrap_used, reason = "tests")]

use crate::common;

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use bowerbird_core::fake::{FakeFeed, FakeMetadataSource};
use bowerbird_core::plugin::{
    ClientDownloadId, DownloadFigures, DownloadState, MetadataSource, PartMetadata, ReleaseDates,
    TitleMetadata, TitleQuery,
};
use bowerbird_core::{ErrorKind, Event, ExternalIds, Kind, OperationError, PartState};
use bowerbird_engine::EngineSettings;
use common::{Rig, World, hd};
use futures::FutureExt;
use futures::future::BoxFuture;
use serde_json::json;
use tokio::sync::Notify;

/// A source that knows only Dune.
fn dune() -> Arc<dyn MetadataSource> {
    let titles = vec![metadata()];
    Arc::new(FakeMetadataSource { titles })
}

/// The worker looks once an hour, so only a wake brings a round sooner.
const POLL: Duration = Duration::from_secs(3600);

fn hourly(world: &World) -> EngineSettings {
    EngineSettings {
        poll_interval_seconds: POLL.as_secs(),
        ..world.settings()
    }
}

fn metadata() -> TitleMetadata {
    TitleMetadata {
        ids: ExternalIds {
            tmdb_id: Some(438_631),
            ..ExternalIds::default()
        },
        parts: vec![PartMetadata {
            running_minutes: None,
            release_dates: ReleaseDates::default(),
            ..PartMetadata::default()
        }],
        ..TitleMetadata::new(Kind::Film, "Dune", Some(2021))
    }
}

/// Only a wake matches a Want added between two rounds.
#[tokio::test(start_paused = true)]
async fn a_want_added_between_rounds_is_matched_at_once() {
    let world = World::new();
    let settings = hourly(&world);
    let rig = Rig::with_settings(world, settings, hd(), |plugins| {
        plugins.metadata_source = dune();
    });
    let registry = rig.world.registry(&rig.profiles);
    rig.engine.start();
    // The paused clock moves only once every task waits: past the first tick, the first
    // round is over.
    let mut every = tokio::time::interval(Duration::from_secs(1));
    every.tick().await;
    every.tick().await;

    let mut events = rig.bus.subscribe();
    let input = json!({"kind": "film", "name": "Dune", "year": 2021, "profile_id": "hd"});
    let added = common::call(&registry, "want_add", input).await;
    let matched = tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            if let Event::WantMatched { want, .. } = events.recv().await.unwrap().event {
                return want;
            }
        }
    })
    .await
    .expect("matched before the next poll");
    assert_eq!(json!(matched.id), added["id"]);
}

/// Knows Dune by name and by id. The first lookup by id waits for the test.
struct Held {
    source: FakeMetadataSource,
    lookups: AtomicU32,
    looking: Notify,
    open: Notify,
}

impl MetadataSource for Held {
    fn search<'a>(
        &'a self,
        query: &'a TitleQuery,
    ) -> BoxFuture<'a, Result<Vec<TitleMetadata>, OperationError>> {
        self.source.search(query)
    }

    fn lookup<'a>(
        &'a self,
        kind: Kind,
        ids: &'a ExternalIds,
    ) -> BoxFuture<'a, Result<TitleMetadata, OperationError>> {
        async move {
            if ids.tmdb_id == Some(HERON) && self.lookups.fetch_add(1, Ordering::Relaxed) == 0 {
                self.looking.notify_one();
                self.open.notified().await;
            }
            self.source.lookup(kind, ids).await
        }
        .boxed()
    }

    fn requests_sent(&self) -> u64 {
        0
    }
}

const HERON: u64 = 7;

/// The loop that matches Wants by their ids holds up none known by name, whose wake the round
/// would spend for nothing; the round leaves the Wants with an id to it.
#[tokio::test]
async fn a_want_by_name_is_matched_while_another_is_looked_up_by_its_id() {
    let heron = TitleMetadata {
        ids: ExternalIds {
            tmdb_id: Some(HERON),
            ..ExternalIds::default()
        },
        ..TitleMetadata::new(Kind::Film, "Heron", Some(2020))
    };
    let source = Arc::new(Held {
        source: FakeMetadataSource {
            titles: vec![metadata(), heron],
        },
        lookups: AtomicU32::new(0),
        looking: Notify::new(),
        open: Notify::new(),
    });
    let rig = Rig::with(World::new(), hd(), |plugins| {
        plugins.metadata_source = source.clone();
    });
    let add = json!({"kind": "film", "name": "Heron", "year": 2020,
        "ids": {"tmdb_id": HERON}, "profile_id": "hd"});
    let by_id = rig.call("want_add", add).await;
    let mut matching = Box::pin(rig.engine.match_named_at(common::now()));
    tokio::select! {
        ended = &mut matching => panic!("ended before the lookup: {ended:?}"),
        () = source.looking.notified() => {}
    }

    let add = json!({"kind": "film", "name": "Dune", "year": 2021, "profile_id": "hd"});
    let by_name = rig.call("want_add", add).await;
    rig.engine.pace().await;
    let matched = async |want: &serde_json::Value| {
        let got = rig.call("want_get", json!({"want_id": want["id"]})).await;
        got["want"]["matched"] == true
    };
    assert!(matched(&by_name).await, "by name, in this round");
    assert!(!matched(&by_id).await, "by id, still looked up");

    source.open.notify_one();
    matching.await.unwrap();
    assert!(matched(&by_id).await, "by id, once looked up");
    assert_eq!(source.lookups.load(Ordering::Relaxed), 1, "asked once");
}

/// The add from search wakes the worker, which matches first; the page's `want_match`
/// with the same id then answers the matched Want rather than a conflict.
#[tokio::test(start_paused = true)]
async fn want_match_after_the_workers_match_answers_the_matched_want() {
    let source = dune();
    let rig = Rig::with(World::new(), hd(), |plugins| {
        plugins.metadata_source = source.clone();
    });
    let mut registry = rig.world.registry(&rig.profiles);
    bowerbird_metadata::register(
        &mut registry,
        &source,
        &rig.store,
        &rig.bus,
        &rig.library_config,
        &bowerbird_http::cache::Caches::new(rig.path("cache")),
        &rig.engine.served(),
        rig.mode,
        &bowerbird_wants::testing::no_refresh_queue(),
    )
    .unwrap();
    let input = json!({"kind": "film", "name": "Dune", "year": 2021,
        "ids": {"tmdb_id": 438_631}, "profile_id": "hd"});
    let added = common::call(&registry, "want_add", input).await;
    rig.engine.pace().await;
    let got = common::call(&registry, "want_get", json!({"want_id": added["id"]})).await;
    assert_eq!(got["want"]["matched"], true, "the worker matched it");

    let asked = json!({"want_id": added["id"], "tmdb_id": 438_631});
    let matched = common::call(&registry, "want_match", asked).await;
    assert_eq!(matched["want"]["matched"], true, "{matched}");
    assert_eq!(matched["change"], json!(null), "the worker matched it");
    assert_eq!(matched["parts"].as_array().map(Vec::len), Some(1));
    let other = json!({"want_id": added["id"], "tmdb_id": 1});
    let refused = common::try_call(&registry, "want_match", other)
        .await
        .unwrap_err();
    assert_eq!(refused.kind, ErrorKind::Conflict, "{refused:?}");
}

/// A canceled Want's running Download leaves the client at the round its cancel
/// wakes, not at the poll an hour on.
#[tokio::test(start_paused = true)]
async fn a_canceled_wants_download_leaves_the_client_at_once() {
    let release = common::release_from("fake", "Heron.2020.1080p.WEB-DL-GROUP");
    let world = World::new();
    let settings = hourly(&world);
    let rig = Rig::with_settings(world, settings, hd(), |plugins| {
        plugins.indexers = common::indexers(vec![("fake", FakeFeed::finding(vec![release]))]);
    });
    let (want, _) = rig
        .matched_film("Heron", 2020, "hd", PartState::Missing, None)
        .await;
    rig.engine
        .search_title(want.title.id.clone())
        .await
        .unwrap();
    rig.engine.tick_at(common::now()).await.unwrap();
    let id = ClientDownloadId::new("fake-1");
    let figures = DownloadFigures::default();
    rig.client
        .set_status(&id, DownloadState::Downloading, 0.1, figures);
    rig.engine.start();
    // The paused clock moves only once every task waits: past the first tick, the first
    // round is over.
    let mut every = tokio::time::interval(Duration::from_secs(1));
    every.tick().await;
    every.tick().await;
    assert!(rig.client.removed().is_empty(), "still running");

    let started = tokio::time::Instant::now();
    rig.call("want_cancel", json!({"want_id": want.id})).await;
    while rig.client.removed().is_empty() {
        every.tick().await;
    }
    assert!(started.elapsed() < POLL / 2, "{:?}", started.elapsed());
    assert_eq!(rig.client.removed(), [id]);
}
