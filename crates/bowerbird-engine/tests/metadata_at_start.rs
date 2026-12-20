//! A Metadata source that does not answer right after a start is tried again before it is a
//! `metadata_unavailable` Warning (#1739).
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use bowerbird_core::id::ProfileId;
use bowerbird_core::plugin::{
    MetadataSource, MetadataSourceName, PartMetadata, TitleMetadata, TitleQuery,
};
use bowerbird_core::{ErrorKind, ExternalIds, Kind, OperationError, Scope, Want, WarningKind};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_metadata::{MetadataSettings, Routing, ShowSource, Watched};
use bowerbird_settings::Live;
use bowerbird_wants::want::{self, NewWant};
use common::World;
use futures::FutureExt as _;
use futures::future::{self, BoxFuture};
use tokio::time::Instant;

/// Unavailable until `up_at`, then knows one film.
struct Late {
    up_at: Option<Instant>,
    calls: AtomicUsize,
}

impl Late {
    fn answer<T>(&self, found: impl FnOnce() -> T) -> Result<T, OperationError> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        match self.up_at {
            Some(up_at) if Instant::now() >= up_at => Ok(found()),
            _ => Err(OperationError::new(
                ErrorKind::Unavailable,
                "Skyhook did not answer",
            )),
        }
    }
}

fn film() -> TitleMetadata {
    TitleMetadata {
        kind: Kind::Film,
        status: None,
        name: "Paper Lanterns".into(),
        year: Some(2019),
        ids: ExternalIds {
            tmdb_id: Some(4_242),
            ..ExternalIds::default()
        },
        parts: vec![PartMetadata::default()],
        poster: None,
        aliases: Vec::new(),
        original_name: None,
        overview: None,
        facts: Default::default(),
        orders: Vec::new(),
        language_names: Vec::new(),
    }
}

impl MetadataSource for Late {
    fn search<'a>(
        &'a self,
        _: &'a TitleQuery,
    ) -> BoxFuture<'a, Result<Vec<TitleMetadata>, OperationError>> {
        future::ready(self.answer(|| vec![film()])).boxed()
    }

    fn lookup<'a>(
        &'a self,
        _: Kind,
        _: &'a ExternalIds,
    ) -> BoxFuture<'a, Result<TitleMetadata, OperationError>> {
        future::ready(self.answer(film)).boxed()
    }

    fn requests_sent(&self) -> u64 {
        0
    }
}

/// An Engine over `late`, as `main` watches it, and a pending Want for its film.
async fn started(world: &World, late: &Arc<Late>) -> (Engine, Want) {
    let watched = Watched::new(
        MetadataSourceName::Skyhook,
        Arc::clone(late) as Arc<dyn MetadataSource>,
        // Skyhook chosen: `Watched` warns only about a source that is asked.
        Routing::new(
            Live::fixed(MetadataSettings {
                shows: ShowSource::Skyhook,
                ..MetadataSettings::default()
            }),
            || false,
        ),
        world.store.clone(),
        world.bus.clone(),
    );
    let plugins = Plugins {
        metadata_source: Arc::new(watched),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let bus = world.bus.clone();
    let want = world
        .store
        .call(move |c| {
            let new = NewWant {
                kind: Kind::Film,
                name: "Paper Lanterns".into(),
                year: Some(2019),
                ids: ExternalIds::default(),
                scope: Scope::default(),
                profile_id: ProfileId::new("hd"),
            };
            want::add(c, &bus, new, "local")
        })
        .await
        .unwrap();
    (engine, want)
}

#[tokio::test(start_paused = true)]
async fn a_metadata_source_that_answers_a_moment_after_a_start_raises_no_warning() {
    let world = World::new();
    let late = Arc::new(Late {
        up_at: Some(Instant::now() + Duration::from_secs(20)),
        calls: AtomicUsize::new(0),
    });
    let (engine, want) = started(&world, &late).await;

    engine.pace().await;

    assert!(
        world
            .open_warnings(WarningKind::MetadataUnavailable)
            .await
            .is_empty()
    );
    let id = want.id.clone();
    let want = world.store.call(move |c| want::get(c, &id)).await.unwrap();
    assert!(want.matched, "{want:#?}");
    assert_eq!(want.title.ids.tmdb_id, Some(4_242));
    // The search: down at 0, 5 and 15 s, answered at 35 s. Then the lookup.
    assert_eq!(late.calls.load(Ordering::Relaxed), 5);
}

#[tokio::test(start_paused = true)]
async fn a_metadata_source_that_never_answers_after_a_start_is_one_warning_after_the_tries() {
    let world = World::new();
    let late = Arc::new(Late {
        up_at: None,
        calls: AtomicUsize::new(0),
    });
    let (engine, _) = started(&world, &late).await;
    let start = Instant::now();

    engine.pace().await;

    assert_eq!(
        late.calls.load(Ordering::Relaxed),
        5,
        "one try and four more"
    );
    assert!(start.elapsed() >= Duration::from_secs(75));
    let open = world.open_warnings(WarningKind::MetadataUnavailable).await;
    assert_eq!(open.len(), 1, "{open:#?}");
}
