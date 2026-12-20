//! A `running` search gives the first 8 films their running time, one lookup each, when the
//! source's search leaves it out (BEHAVIORS 8.14, #2339).
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use bowerbird_cache::Caches;
use bowerbird_core::plugin::{MetadataSource, PartMetadata, TitleMetadata, TitleQuery};
use bowerbird_core::{
    CallContext, Caller, ErrorKind, EventBus, ExternalIds, Kind, Mode, OperationError, Registry,
};
use futures::FutureExt as _;
use futures::future::{self, BoxFuture};
use serde_json::{Value, json};

const FIRST: u64 = 900001;
/// The one film whose lookup fails.
const FAILING: u64 = 900003;

fn film(tmdb_id: u64, minutes: Option<u32>) -> TitleMetadata {
    TitleMetadata {
        kind: Kind::Film,
        name: "Harbor Lights".into(),
        year: Some(2001),
        ids: ExternalIds {
            tmdb_id: Some(tmdb_id),
            ..ExternalIds::default()
        },
        parts: minutes
            .map(|minutes| PartMetadata {
                running_minutes: Some(minutes),
                ..PartMetadata::default()
            })
            .into_iter()
            .collect(),
        poster: None,
        aliases: Vec::new(),
        original_name: None,
        overview: None,
        status: None,
        facts: Default::default(),
        orders: Vec::new(),
        language_names: Vec::new(),
    }
}

/// The running time a lookup answers for `tmdb_id`.
fn minutes(tmdb_id: u64) -> u32 {
    u32::try_from(tmdb_id - FIRST).unwrap() + 90
}

/// Answers a film search with `films` films in one order; a lookup with the film whole, but
/// for [`FAILING`]. `whole`: the search already answers each film whole.
struct Films {
    films: u64,
    whole: bool,
    lookups: AtomicUsize,
}

impl Films {
    fn new(films: u64, whole: bool) -> Arc<Self> {
        Arc::new(Self {
            films,
            whole,
            lookups: AtomicUsize::new(0),
        })
    }
}

impl MetadataSource for Films {
    fn search<'a>(
        &'a self,
        _: &'a TitleQuery,
    ) -> BoxFuture<'a, Result<Vec<TitleMetadata>, OperationError>> {
        let films = (FIRST..FIRST + self.films)
            .map(|id| film(id, self.whole.then(|| minutes(id))))
            .collect();
        future::ready(Ok(films)).boxed()
    }

    fn lookup<'a>(
        &'a self,
        _: Kind,
        ids: &'a ExternalIds,
    ) -> BoxFuture<'a, Result<TitleMetadata, OperationError>> {
        self.lookups.fetch_add(1, Ordering::Relaxed);
        let id = ids.tmdb_id.unwrap();
        let answer = if id == FAILING {
            Err(OperationError::new(ErrorKind::Unavailable, "no answer"))
        } else {
            Ok(film(id, Some(minutes(id))))
        };
        future::ready(answer).boxed()
    }

    fn requests_sent(&self) -> u64 {
        0
    }

    fn searches_whole(&self, _: Kind) -> bool {
        self.whole
    }
}

fn registry(dir: &tempfile::TempDir, source: Arc<dyn MetadataSource>) -> Registry {
    let store = bowerbird_wants::testing::store(dir);
    let libraries = tokio::sync::watch::channel(Arc::new(BTreeMap::new())).1;
    let mut registry = Registry::default();
    bowerbird_metadata::register(
        &mut registry,
        &source,
        &store,
        &EventBus::default(),
        &bowerbird_library::LibraryConfig::new(libraries),
        &Caches::new(dir.path().join("cache")),
        &bowerbird_wants::testing::served(),
        Mode::Active,
        &bowerbird_wants::testing::no_refresh_queue(),
    )
    .unwrap();
    registry
}

/// Each result's running time, in the order served.
async fn search(registry: &Registry, running: bool) -> Vec<Option<u64>> {
    let context = CallContext {
        caller: Caller::User(bowerbird_core::id::UserId::generate()),
    };
    let args = json!({"kind": "film", "name": "Harbor Lights", "running": running});
    let found: Value = registry.call(context, "title_search", args).await.unwrap();
    (found["titles"].as_array().unwrap().iter())
        .map(|found| found["title"]["parts"][0]["running_minutes"].as_u64())
        .collect()
}

#[tokio::test]
async fn a_running_search_looks_up_the_first_8_films_and_a_failed_lookup_leaves_one_out() {
    let dir = tempfile::tempdir().unwrap();
    let source = Films::new(10, false);
    let registry = registry(&dir, source.clone());

    let served = search(&registry, true).await;

    let mut expected: Vec<_> = (FIRST..FIRST + 8)
        .map(|id| (id != FAILING).then(|| u64::from(minutes(id))))
        .collect();
    expected.extend([None, None]);
    assert_eq!(served, expected);
    assert_eq!(source.lookups.load(Ordering::Relaxed), 8);
}

#[tokio::test]
async fn a_search_not_for_matching_a_file_looks_nothing_up() {
    let dir = tempfile::tempdir().unwrap();
    let source = Films::new(10, false);
    let registry = registry(&dir, source.clone());

    let served = search(&registry, false).await;

    assert_eq!(served, vec![None; 10]);
    assert_eq!(source.lookups.load(Ordering::Relaxed), 0);
}

#[tokio::test]
async fn a_source_that_searches_whole_costs_no_lookup() {
    let dir = tempfile::tempdir().unwrap();
    let source = Films::new(10, true);
    let registry = registry(&dir, source.clone());

    let served = search(&registry, true).await;

    let expected: Vec<_> = (FIRST..FIRST + 10)
        .map(|id| Some(u64::from(minutes(id))))
        .collect();
    assert_eq!(served, expected);
    assert_eq!(source.lookups.load(Ordering::Relaxed), 0);
}
