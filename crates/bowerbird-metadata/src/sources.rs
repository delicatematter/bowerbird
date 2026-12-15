use std::sync::Arc;

use bowerbird_core::plugin::{MetadataSource, MetadataSourceName, TitleMetadata, TitleQuery};
use bowerbird_core::{ErrorKind, EventBus, ExternalIds, Frequency, Kind, OperationError};
use bowerbird_settings::Live;
use bowerbird_store::{Store, StoreError};
use bowerbird_wants::warning;
use futures::FutureExt as _;
use futures::future::BoxFuture;

use crate::metadata_settings::{FilmSource, MetadataSettings, ShowSource};

/// Which Metadata source a call goes to now. `tvdb_keyed` is a closure, not the tvdb `Live`,
/// so this crate need not depend on bowerbird-tvdb; `follow` takes that `Live` to watch it.
#[derive(Clone)]
pub struct Routing {
    chosen: Live<MetadataSettings>,
    tvdb_keyed: Arc<dyn Fn() -> bool + Send + Sync>,
}

impl Routing {
    pub fn new(
        chosen: Live<MetadataSettings>,
        tvdb_keyed: impl Fn() -> bool + Send + Sync + 'static,
    ) -> Self {
        Self {
            chosen,
            tvdb_keyed: Arc::new(tvdb_keyed),
        }
    }

    fn films(&self) -> MetadataSourceName {
        match self.chosen.get().films {
            FilmSource::Tmdb => MetadataSourceName::Tmdb,
            FilmSource::RadarrMetadata => MetadataSourceName::RadarrMetadata,
        }
    }

    fn shows(&self) -> MetadataSourceName {
        match self.chosen.get().shows {
            ShowSource::Tmdb => MetadataSourceName::Tmdb,
            ShowSource::Skyhook if (self.tvdb_keyed)() => MetadataSourceName::Tvdb,
            ShowSource::Skyhook => MetadataSourceName::Skyhook,
        }
    }

    /// Whether films or shows go to `source` now.
    pub fn routes(&self, source: MetadataSourceName) -> bool {
        self.films() == source || self.shows() == source
    }

    /// Closes the `metadata_unavailable` of every source no call goes to now: nothing would
    /// ever close it, since only a source's answer does.
    pub fn close_unrouted(
        &self,
        connection: &mut rusqlite::Connection,
        bus: &EventBus,
    ) -> Result<(), StoreError> {
        for &source in MetadataSourceName::ALL {
            if !self.routes(source) {
                warning::source_available(connection, bus, source)?;
            }
        }
        Ok(())
    }

    /// [`Self::close_unrouted`] at start, then after each save of `metadata` or of
    /// `tvdb`, whose key `tvdb_keyed` reads.
    pub async fn follow<T: Send + Sync>(self, mut tvdb: Live<T>, store: Store, bus: EventBus) {
        let mut chosen = self.chosen.clone();
        loop {
            let (routing, bus) = (self.clone(), bus.clone());
            let closed = store
                .call(move |connection| routing.close_unrouted(connection, &bus))
                .await;
            if let Err(error) = closed {
                tracing::warn!(%error, "metadata Warnings not closed");
            }
            tokio::select! {
                true = chosen.changed() => {}
                true = tvdb.changed() => {}
                else => return,
            }
        }
    }
}

/// Every Metadata source behind one `MetadataSource`: every operation and the worker ask
/// it, and `routing` picks by Kind at each call. A call in flight keeps its source.
pub struct Sources {
    pub routing: Routing,
    pub tmdb: Arc<dyn MetadataSource>,
    pub radarr_metadata: Arc<dyn MetadataSource>,
    pub skyhook: Arc<dyn MetadataSource>,
    pub tvdb: Arc<dyn MetadataSource>,
}

impl Sources {
    fn source(&self, name: MetadataSourceName) -> &dyn MetadataSource {
        match name {
            MetadataSourceName::Tmdb => self.tmdb.as_ref(),
            MetadataSourceName::RadarrMetadata => self.radarr_metadata.as_ref(),
            MetadataSourceName::Skyhook => self.skyhook.as_ref(),
            MetadataSourceName::Tvdb => self.tvdb.as_ref(),
        }
    }

    fn films(&self) -> &dyn MetadataSource {
        self.source(self.routing.films())
    }

    fn shows(&self) -> &dyn MetadataSource {
        self.source(self.routing.shows())
    }

    fn of(&self, kind: Kind) -> &dyn MetadataSource {
        if kind.is_show() {
            self.shows()
        } else {
            self.films()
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
        self.tmdb.requests_sent()
            + self.radarr_metadata.requests_sent()
            + self.skyhook.requests_sent()
            + self.tvdb.requests_sent()
    }

    fn searches_whole(&self, kind: Kind) -> bool {
        self.of(kind).searches_whole(kind)
    }

    fn unusable(&self) -> Option<OperationError> {
        self.films().unusable().or_else(|| self.shows().unusable())
    }

    /// The lower of the two chosen sources'.
    fn calls_allowed(&self) -> Option<Frequency> {
        let films = self.films().calls_allowed();
        let shows = self.shows().calls_allowed();
        films.into_iter().chain(shows).reduce(Frequency::slower)
    }
}

/// A source whose refusal or outage raises a `metadata_unavailable` Warning, closed by
/// its next answer. Not found, or a bad question, is an answer. A refusal that ends after
/// `routing` moved off the source raises nothing.
pub struct Watched {
    name: MetadataSourceName,
    source: Arc<dyn MetadataSource>,
    routing: Routing,
    store: Store,
    bus: EventBus,
}

impl Watched {
    pub fn new(
        name: MetadataSourceName,
        source: Arc<dyn MetadataSource>,
        routing: Routing,
        store: Store,
        bus: EventBus,
    ) -> Self {
        Self {
            name,
            source,
            routing,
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
                let routing = self.routing.clone();
                // Asked on the one connection, so `close_unrouted` after a settings change
                // either sees this Warning or this sees the new routing.
                self.store
                    .call(move |connection| {
                        if !routing.routes(name) {
                            return Ok(());
                        }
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

    fn calls_allowed(&self) -> Option<Frequency> {
        self.source.calls_allowed()
    }
}
