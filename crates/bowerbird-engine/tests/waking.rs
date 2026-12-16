//! A person's act wakes the worker rather than waiting for its poll (#735).
#![allow(clippy::unwrap_used, reason = "tests")]

mod common;

use std::sync::Arc;
use std::time::Duration;

use bowerbird_core::fake::FakeMetadataSource;
use bowerbird_core::id::TitleId;
use bowerbird_core::plugin::{MetadataSource, PartMetadata, ReleaseDates, TitleMetadata};
use bowerbird_core::{CallContext, Caller, Event, ExternalIds, Kind};
use bowerbird_engine::{EngineSettings, Plugins};
use bowerbird_rules::Profiles;
use common::World;
use serde_json::json;

fn hd() -> Profiles {
    common::profiles(json!({"hd": {"levels": [{"resolution": "1080p"}]}}))
}

fn dune() -> TitleMetadata {
    TitleMetadata {
        kind: Kind::Film,
        status: None,
        name: "Dune".into(),
        year: Some(2021),
        ids: ExternalIds {
            tmdb_id: Some(438_631),
            ..ExternalIds::default()
        },
        parts: vec![PartMetadata {
            running_minutes: None,
            release_dates: ReleaseDates::default(),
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

async fn match_attempts(world: &World) -> i64 {
    world
        .store
        .call(|c| Ok(c.query_row("SELECT COUNT(*) FROM match_attempt", [], |row| row.get(0))?))
        .await
        .unwrap()
}

/// The poll is an hour, so only a wake matches a Want added between two rounds.
#[tokio::test]
async fn a_want_added_between_rounds_is_matched_at_once() {
    let world = World::new();
    let registry = world.registry(&hd());
    let plugins = Plugins {
        metadata_source: Arc::new(FakeMetadataSource {
            titles: vec![dune()],
        }),
        profiles: hd(),
        ..world.plugins()
    };
    let settings = EngineSettings {
        poll_interval_seconds: 3600,
        ..world.settings()
    };
    let engine = world.engine(settings, plugins);
    // A try for a Title that is not there: a round sweeps it without spending the match
    // spacing, so its going shows the first round has run.
    world
        .store
        .call(|c| {
            bowerbird_metadata::record_attempt(c, &TitleId::generate(), "", &[], true, 0, None)
        })
        .await
        .unwrap();
    engine.start();
    tokio::time::timeout(Duration::from_secs(5), async {
        let mut every = tokio::time::interval(Duration::from_millis(20));
        while match_attempts(&world).await > 0 {
            every.tick().await;
        }
    })
    .await
    .expect("the first round");

    let mut events = world.bus.subscribe();
    let caller = Caller::User(bowerbird_core::id::UserId::generate());
    let input = json!({"kind": "film", "name": "Dune", "year": 2021, "profile_id": "hd"});
    let added = registry
        .call(CallContext { caller }, "want_add", input)
        .await
        .unwrap();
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

/// #1871: the add from search wakes the worker, which matches first; the page's `want_match`
/// with the same id then answers the matched Want rather than a conflict.
#[tokio::test(start_paused = true)]
async fn want_match_after_the_workers_match_answers_the_matched_want() {
    let world = World::new();
    let mut registry = world.registry(&hd());
    let source: Arc<dyn MetadataSource> = Arc::new(FakeMetadataSource {
        titles: vec![dune()],
    });
    let plugins = Plugins {
        metadata_source: Arc::clone(&source),
        profiles: hd(),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    bowerbird_metadata::register(
        &mut registry,
        &source,
        &world.store,
        &world.bus,
        &world.library_config,
        &bowerbird_cache::Caches::new(world.path("cache")),
        &engine.served(),
        world.mode,
    )
    .unwrap();
    let call = async |name: &str, input: serde_json::Value| {
        let caller = Caller::User(bowerbird_core::id::UserId::generate());
        registry.call(CallContext { caller }, name, input).await
    };
    let input = json!({"kind": "film", "name": "Dune", "year": 2021,
        "ids": {"tmdb_id": 438_631}, "profile_id": "hd"});
    let added = call("want_add", input).await.unwrap();
    engine.pace().await;
    let got = call("want_get", json!({"want_id": added["id"]})).await;
    assert_eq!(
        got.unwrap()["want"]["matched"],
        true,
        "the worker matched it"
    );

    let asked = json!({"want_id": added["id"], "tmdb_id": 438_631});
    let matched = call("want_match", asked).await.unwrap();
    assert_eq!(matched["want"]["matched"], true, "{matched}");
    assert_eq!(matched["change"], json!(null), "the worker matched it");
    assert_eq!(matched["parts"].as_array().map(Vec::len), Some(1));
    let other = json!({"want_id": added["id"], "tmdb_id": 1});
    let refused = call("want_match", other).await.unwrap_err();
    assert_eq!(
        refused.kind,
        bowerbird_core::ErrorKind::Conflict,
        "{refused:?}"
    );
}
