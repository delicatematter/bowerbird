//! A source that refuses or is down raises one `metadata_unavailable` Warning, and its
//! next answer closes it.
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use bowerbird_core::plugin::{MetadataSource, MetadataSourceName, TitleMetadata, TitleQuery};
use bowerbird_core::{ErrorKind, EventBus, ExternalIds, Kind, OperationError, WarningKind};
use bowerbird_metadata::{MetadataSettings, Routing, Watched};
use bowerbird_settings::Live;
use bowerbird_store::Store;
use bowerbird_wants::warning;
use futures::FutureExt as _;
use futures::future::{self, BoxFuture};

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
                "Skyhook refused Bowerbird (403 Forbidden)",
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
        MetadataSourceName::Skyhook,
        Arc::clone(&flaky) as Arc<dyn MetadataSource>,
        Routing::new(Live::fixed(MetadataSettings::default()), || false),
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
    assert_eq!(open[0].metadata_source, Some(MetadataSourceName::Skyhook));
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
    let keyed = Arc::new(AtomicBool::new(true));
    let routing = {
        let keyed = Arc::clone(&keyed);
        Routing::new(Live::fixed(MetadataSettings::default()), move || {
            keyed.load(Ordering::Relaxed)
        })
    };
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

    keyed.store(false, Ordering::Relaxed);
    close().await.unwrap();
    let open = store.call(|c| warning::list(c)).await.unwrap();
    assert!(open.is_empty(), "the key is cleared: {open:#?}");

    assert!(
        watched.search(&query).await.is_err(),
        "a call already on its way"
    );
    let open = store.call(|c| warning::list(c)).await.unwrap();
    assert!(open.is_empty(), "raises nothing once moved off: {open:#?}");
}

/// Answers every call with an error of `kind`, and counts the calls; `unusable` when set.
struct Failing {
    kind: ErrorKind,
    calls: AtomicUsize,
    unusable: bool,
}

impl MetadataSource for Failing {
    fn search<'a>(
        &'a self,
        _: &'a TitleQuery,
    ) -> BoxFuture<'a, Result<Vec<TitleMetadata>, OperationError>> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        future::ready(Err(OperationError::new(self.kind, "no"))).boxed()
    }

    fn lookup<'a>(
        &'a self,
        _: Kind,
        _: &'a ExternalIds,
    ) -> BoxFuture<'a, Result<TitleMetadata, OperationError>> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        future::ready(Err(OperationError::new(self.kind, "no"))).boxed()
    }

    fn requests_sent(&self) -> u64 {
        0
    }

    fn unusable(&self) -> Option<OperationError> {
        self.unusable
            .then(|| OperationError::new(ErrorKind::Unavailable, "no TMDB API key is set"))
    }
}

/// The Warnings open after `searches` searches of a source failing with `kind`, and its calls.
async fn after_searches(kind: ErrorKind, unusable: bool, searches: usize) -> (usize, usize) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path().join("bowerbird.db"), &[bowerbird_wants::TABLES]).unwrap();
    let failing = Arc::new(Failing {
        kind,
        calls: AtomicUsize::new(0),
        unusable,
    });
    let watched = Watched::new(
        MetadataSourceName::Skyhook,
        Arc::clone(&failing) as Arc<dyn MetadataSource>,
        Routing::new(Live::fixed(MetadataSettings::default()), || false),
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
    assert_eq!(after_searches(ErrorKind::Forbidden, false, 1).await, (1, 1));
}

#[tokio::test(start_paused = true)]
async fn only_the_first_call_after_a_start_is_tried_again() {
    assert_eq!(
        after_searches(ErrorKind::Unavailable, false, 1).await,
        (1, 5)
    );
    assert_eq!(
        after_searches(ErrorKind::Unavailable, false, 2).await,
        (1, 6),
        "the second call is tried once"
    );
}

#[tokio::test(start_paused = true)]
async fn an_unusable_source_at_start_is_tried_once() {
    assert_eq!(
        after_searches(ErrorKind::Unavailable, true, 1).await,
        (1, 1)
    );
}
