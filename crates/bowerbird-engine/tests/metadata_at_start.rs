//! A Metadata source that does not answer right after a start is tried again before it is a
//! `metadata_unavailable` Warning.
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]

use crate::common;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use bowerbird_core::id::ProfileId;
use bowerbird_core::plugin::{
    MetadataSource, MetadataSourceName, PartMetadata, TitleMetadata, TitleQuery,
};
use bowerbird_core::{ErrorKind, ExternalIds, Kind, OperationError, Scope, Want, WarningKind};
use bowerbird_metadata::{MetadataSettings, Routing, ShowSource, Watched};
use bowerbird_settings::Live;
use bowerbird_wants::want::{self, NewWant};
use common::{Rig, World};
use futures::FutureExt as _;
use futures::future::{self, BoxFuture};
use serde_json::json;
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
                "TheTVDB did not answer",
            )),
        }
    }
}

fn film() -> TitleMetadata {
    TitleMetadata {
        ids: ExternalIds {
            tmdb_id: Some(4_242),
            ..ExternalIds::default()
        },
        parts: vec![PartMetadata::default()],
        ..TitleMetadata::new(Kind::Film, "Paper Lanterns", Some(2019))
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
async fn started(late: &Arc<Late>) -> (Rig, Want) {
    let world = World::new();
    let watched = Watched::new(
        MetadataSourceName::Tvdb,
        Arc::clone(late) as Arc<dyn MetadataSource>,
        // TheTVDB chosen: `Watched` warns only about a source that is asked.
        Routing::new(Live::fixed(MetadataSettings {
            shows: ShowSource::Tvdb,
            ..MetadataSettings::default()
        })),
        world.store.clone(),
        world.bus.clone(),
    );
    let rig = Rig::with(world, json!({}), |plugins| {
        plugins.metadata_source = Arc::new(watched);
    });
    let bus = rig.bus.clone();
    let want = rig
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
    (rig, want)
}

/// One that answers 20 seconds after a start matches the Want and raises nothing: the search
/// is down at 0, 5 and 15 s and answered at 35 s, then the lookup. One that never answers is
/// one Warning after one try and four more.
#[tokio::test(start_paused = true)]
async fn a_metadata_source_down_at_a_start_warns_only_after_the_tries() {
    for (up_after, matched, warnings) in [(Some(20), true, 0), (None, false, 1)] {
        let case = format!("up after {up_after:?} s");
        let start = Instant::now();
        let late = Arc::new(Late {
            up_at: up_after.map(|seconds| start + Duration::from_secs(seconds)),
            calls: AtomicUsize::new(0),
        });
        let (rig, want) = started(&late).await;

        rig.engine
            .pace_at(bowerbird_core::date::now_seconds())
            .await;

        assert_eq!(late.calls.load(Ordering::Relaxed), 5, "{case}");
        if !matched {
            assert!(start.elapsed() >= Duration::from_secs(75), "{case}");
        }
        let open = rig.open_warnings(WarningKind::MetadataUnavailable).await;
        assert_eq!(open.len(), warnings, "{case}: {open:#?}");
        let want = (rig.store).call(move |c| want::get(c, &want.id)).await;
        let want = want.unwrap();
        assert_eq!(want.matched, matched, "{case}: {want:#?}");
        let found = matched.then_some(4_242);
        assert_eq!(want.title.ids.tmdb_id, found, "{case}");
    }
}
