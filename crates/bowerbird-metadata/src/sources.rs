use std::sync::Arc;

use bowerbird_core::plugin::{MetadataSource, MetadataSourceName, TitleMetadata, TitleQuery};
use bowerbird_core::{ErrorKind, EventBus, ExternalIds, Kind, OperationError};
use bowerbird_store::Store;
use bowerbird_wants::warning;
use futures::FutureExt as _;
use futures::future::BoxFuture;

/// The source for films and the source for shows behind one `MetadataSource`: every
/// operation and the worker ask it, and the Kind picks.
pub struct Sources {
    pub films: Arc<dyn MetadataSource>,
    pub shows: Arc<dyn MetadataSource>,
}

impl Sources {
    fn of(&self, kind: Kind) -> &dyn MetadataSource {
        if kind.is_show() {
            self.shows.as_ref()
        } else {
            self.films.as_ref()
        }
    }
}

impl MetadataSource for Sources {
    fn search<'a>(
        &'a self,
        query: &'a TitleQuery,
    ) -> BoxFuture<'a, Result<Vec<TitleMetadata>, OperationError>> {
        self.of(query.kind).search(query)
    }

    fn lookup<'a>(
        &'a self,
        kind: Kind,
        ids: &'a ExternalIds,
    ) -> BoxFuture<'a, Result<TitleMetadata, OperationError>> {
        self.of(kind).lookup(kind, ids)
    }

    fn requests_sent(&self) -> u64 {
        // TMDB may serve both.
        if Arc::ptr_eq(&self.films, &self.shows) {
            return self.films.requests_sent();
        }
        self.films.requests_sent() + self.shows.requests_sent()
    }

    fn searches_whole(&self, kind: Kind) -> bool {
        self.of(kind).searches_whole(kind)
    }

    fn unusable(&self) -> Option<OperationError> {
        self.films.unusable().or_else(|| self.shows.unusable())
    }
}

/// A source whose refusal or outage raises a `metadata_unavailable` Warning, closed by
/// its next answer. Not found, or a bad question, is an answer.
pub struct Watched {
    name: MetadataSourceName,
    source: Arc<dyn MetadataSource>,
    store: Store,
    bus: EventBus,
}

impl Watched {
    pub fn new(
        name: MetadataSourceName,
        source: Arc<dyn MetadataSource>,
        store: Store,
        bus: EventBus,
    ) -> Self {
        Self {
            name,
            source,
            store,
            bus,
        }
    }

    async fn saw<T>(&self, result: &Result<T, OperationError>) {
        let failed = match result {
            Err(error) if matches!(error.kind, ErrorKind::Unavailable | ErrorKind::Forbidden) => {
                Some(error)
            }
            _ => None,
        };
        let (bus, name) = (self.bus.clone(), self.name);
        let written = match failed {
            Some(error) => {
                let message = format!("{}: {}", name.label(), error.message);
                let message = match &error.hint {
                    Some(hint) => format!("{message} ({hint})"),
                    None => message,
                };
                let reason = error.message.clone();
                self.store
                    .call(move |connection| {
                        warning::source_unavailable(connection, &bus, name, reason, message)
                    })
                    .await
            }
            None => {
                self.store
                    .call(move |connection| {
                        warning::source_available(connection, &bus, name).map(|_| ())
                    })
                    .await
            }
        };
        if let Err(error) = written {
            tracing::warn!(%error, source = %name, "metadata Warning not written");
        }
    }
}

impl MetadataSource for Watched {
    fn search<'a>(
        &'a self,
        query: &'a TitleQuery,
    ) -> BoxFuture<'a, Result<Vec<TitleMetadata>, OperationError>> {
        async move {
            let result = self.source.search(query).await;
            self.saw(&result).await;
            result
        }
        .boxed()
    }

    fn lookup<'a>(
        &'a self,
        kind: Kind,
        ids: &'a ExternalIds,
    ) -> BoxFuture<'a, Result<TitleMetadata, OperationError>> {
        async move {
            let result = self.source.lookup(kind, ids).await;
            self.saw(&result).await;
            result
        }
        .boxed()
    }

    fn requests_sent(&self) -> u64 {
        self.source.requests_sent()
    }

    fn searches_whole(&self, kind: Kind) -> bool {
        self.source.searches_whole(kind)
    }

    fn unusable(&self) -> Option<OperationError> {
        self.source.unusable()
    }
}
