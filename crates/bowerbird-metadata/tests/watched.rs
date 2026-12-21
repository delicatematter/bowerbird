//! A source that refuses or is down raises one `metadata_unavailable` Warning, and its
//! next answer closes it.
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use bowerbird_core::plugin::{MetadataSource, MetadataSourceName, TitleMetadata, TitleQuery};
use bowerbird_core::store::Store;
use bowerbird_core::{ErrorKind, EventBus, ExternalIds, Kind, OperationError, WarningKind};
use bowerbird_metadata::{MetadataSettings, Routing, ShowSource, Watched};
use bowerbird_settings::Live;
use bowerbird_wants::warning;
use futures::FutureExt as _;
use futures::future::{self, BoxFuture};

/// Shows from TheTVDB: `Watched` warns only about a source asked.
fn tvdb_chosen() -> Live<MetadataSettings> {
    Live::fixed(MetadataSettings {
        shows: ShowSource::Tvdb,
        ..MetadataSettings::default()
    })
}

/// Down until told otherwise; then it answers that it knows nothing.
#[derive(Default)]
struct Flaky {
    up: AtomicBool,
}

impl Flaky {
    fn answer<T>(&self) -> Result<T, OperationError> {
        if self.up.load(Ordering::Relaxed) {
            Err(OperationError::new(ErrorKind::NotFound, "no such show"))
        } else {
            Err(OperationError::new(
                ErrorKind::Forbidden,
                "TheTVDB refused Bowerbird (403 Forbidden)",
            ))
        }
    }
}

impl MetadataSource for Flaky {
    fn search<'a>(
        &'a self,
        _: &'a TitleQuery,
    ) -> BoxFuture<'a, Result<Vec<TitleMetadata>, OperationError>> {
        future::ready(self.answer()).boxed()
    }

    fn lookup<'a>(
        &'a self,
        _: Kind,
        _: &'a ExternalIds,
    ) -> BoxFuture<'a, Result<TitleMetadata, OperationError>> {
        future::ready(self.answer()).boxed()
    }

    fn requests_sent(&self) -> u64 {
        0
    }
}

#[tokio::test]
async fn a_refusing_source_raises_one_warning_that_its_next_answer_closes() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path().join("bowerbird.db"), &[bowerbird_wants::TABLES]).unwrap();
    let flaky = Arc::new(Flaky::default());
    let watched = Watched::new(
        MetadataSourceName::Tvdb,
        Arc::clone(&flaky) as Arc<dyn MetadataSource>,
        Routing::new(tvdb_chosen()),
        store.clone(),
        EventBus::default(),
    );
    let query = TitleQuery {
        kind: Kind::Show,
        name: "Friends".into(),
        year: None,
    };
    for _ in 0..3 {
        assert!(watched.search(&query).await.is_err());
    }
    let open = store.call(|c| warning::list(c)).await.unwrap();
    assert_eq!(open.len(), 1, "one, however often it refuses");
    assert_eq!(open[0].kind, WarningKind::MetadataUnavailable);
    assert_eq!(
        open[0].metadata_source,
        Some(MetadataSourceName::Tvdb.into())
    );
    assert!(open[0].message.contains("refused"), "{}", open[0].message);

    flaky.up.store(true, Ordering::Relaxed);
    let answered = watched.lookup(Kind::Show, &ExternalIds::default()).await;
    assert_eq!(answered.unwrap_err().kind, ErrorKind::NotFound);
    let open = store.call(|c| warning::list(c)).await.unwrap();
    assert!(open.is_empty(), "not found is an answer: {open:#?}");
}

#[tokio::test]
async fn a_warning_closes_once_no_call_goes_to_its_source() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path().join("bowerbird.db"), &[bowerbird_wants::TABLES]).unwrap();
    let bus = EventBus::default();
    let chosen = MetadataSettings {
        shows: ShowSource::Tvdb,
        ..MetadataSettings::default()
    };
    let (_dir, saved, chosen) = bowerbird_settings::testing::started(&chosen);
    let routing = Routing::new(chosen);
    let watched = Watched::new(
        MetadataSourceName::Tvdb,
        Arc::new(Flaky::default()),
        routing.clone(),
        store.clone(),
        bus.clone(),
    );
    let query = TitleQuery {
        kind: Kind::Show,
        name: "Harbor Lights".into(),
        year: None,
    };
    let close = || {
        let (routing, bus) = (routing.clone(), bus.clone());
        store.call(move |c| routing.close_unrouted(c, &bus))
    };

    assert!(watched.search(&query).await.is_err());
    close().await.unwrap();
    let open = store.call(|c| warning::list(c)).await.unwrap();
    assert_eq!(open.len(), 1, "shows still go there: {open:#?}");

    bowerbird_settings::testing::save(&saved, serde_json::json!({"metadata.shows": "tmdb"}));
    close().await.unwrap();
    let open = store.call(|c| warning::list(c)).await.unwrap();
    assert!(open.is_empty(), "shows go to TMDB: {open:#?}");

    assert!(
        watched.search(&query).await.is_err(),
        "a call already on its way"
    );
    let open = store.call(|c| warning::list(c)).await.unwrap();
    assert!(open.is_empty(), "raises nothing once moved off: {open:#?}");
}

/// Answers every call with `error`, and counts the calls; `unusable` when set.
struct Failing {
    error: OperationError,
    calls: AtomicUsize,
    unusable: bool,
}

impl MetadataSource for Failing {
    fn search<'a>(
        &'a self,
        _: &'a TitleQuery,
    ) -> BoxFuture<'a, Result<Vec<TitleMetadata>, OperationError>> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        future::ready(Err(self.error.clone())).boxed()
    }

    fn lookup<'a>(
        &'a self,
        _: Kind,
        _: &'a ExternalIds,
    ) -> BoxFuture<'a, Result<TitleMetadata, OperationError>> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        future::ready(Err(self.error.clone())).boxed()
    }

    fn requests_sent(&self) -> u64 {
        0
    }

    fn unusable(&self) -> Option<OperationError> {
        self.unusable
            .then(|| OperationError::new(ErrorKind::Unavailable, "no TMDB API key is set"))
    }
}

fn no(kind: ErrorKind) -> OperationError {
    OperationError::new(kind, "no")
}

/// The Warnings open after `searches` searches of a source failing with `error`, and its calls.
async fn after_searches(error: OperationError, unusable: bool, searches: usize) -> (usize, usize) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path().join("bowerbird.db"), &[bowerbird_wants::TABLES]).unwrap();
    let failing = Arc::new(Failing {
        error,
        calls: AtomicUsize::new(0),
        unusable,
    });
    let watched = Watched::new(
        MetadataSourceName::Tvdb,
        Arc::clone(&failing) as Arc<dyn MetadataSource>,
        Routing::new(tvdb_chosen()),
        store.clone(),
        EventBus::default(),
    );
    let query = TitleQuery {
        kind: Kind::Show,
        name: "Harbor Lights".into(),
        year: None,
    };
    for _ in 0..searches {
        watched.search(&query).await.unwrap_err();
    }
    let open = store.call(|c| warning::list(c)).await.unwrap();
    (open.len(), failing.calls.load(Ordering::Relaxed))
}

#[tokio::test(start_paused = true)]
async fn a_refusal_at_start_is_a_warning_at_once() {
    assert_eq!(
        after_searches(no(ErrorKind::Forbidden), false, 1).await,
        (1, 1)
    );
}

#[tokio::test(start_paused = true)]
async fn only_the_first_call_after_a_start_is_tried_again() {
    assert_eq!(
        after_searches(no(ErrorKind::Unavailable), false, 1).await,
        (1, 5)
    );
    assert_eq!(
        after_searches(no(ErrorKind::Unavailable), false, 2).await,
        (1, 6),
        "the second call is tried once"
    );
}

#[tokio::test(start_paused = true)]
async fn an_unusable_source_at_start_is_tried_once() {
    assert_eq!(
        after_searches(no(ErrorKind::Unavailable), true, 1).await,
        (1, 1)
    );
}

/// #2311: a source that says when to ask again is up; a try before then is refused unasked.
#[tokio::test(start_paused = true)]
async fn a_source_asking_to_wait_at_start_is_a_warning_at_once() {
    let mut busy = no(ErrorKind::Unavailable);
    busy.retry_after = Some(Duration::from_secs(300));
    assert_eq!(after_searches(busy, false, 1).await, (1, 1));
}
