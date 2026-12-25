use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use bowerbird_core::plugin::{MetadataSource, MetadataSourceName, TitleMetadata, TitleQuery};
use bowerbird_core::start::{self, START_WAITS};
use bowerbird_core::store::{Store, StoreError};
use bowerbird_core::{ErrorKind, EventBus, ExternalIds, Frequency, Kind, OperationError};
use bowerbird_http::TOO_OLD_HINT;
use bowerbird_settings::Live;
use bowerbird_wants::warning;
use futures::FutureExt as _;
use futures::future::BoxFuture;

use crate::metadata_settings::{FilmSource, MetadataSettings, ShowSource};

/// Which Metadata source a call goes to now.
#[derive(Clone)]
pub struct Routing {
    chosen: Live<MetadataSettings>,
}

impl Routing {
    pub fn new(chosen: Live<MetadataSettings>) -> Self {
        Self { chosen }
    }

    /// The source films are asked now.
    pub fn films(&self) -> MetadataSourceName {
        match self.chosen.get().films {
            FilmSource::Tmdb => MetadataSourceName::Tmdb,
            FilmSource::Relay => MetadataSourceName::Relay,
        }
    }

    /// The source shows are asked now.
    pub fn shows(&self) -> MetadataSourceName {
        match self.chosen.get().shows {
            ShowSource::Tmdb => MetadataSourceName::Tmdb,
            ShowSource::Tvdb => MetadataSourceName::Tvdb,
            ShowSource::Relay => MetadataSourceName::Relay,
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
        if !self.routes(MetadataSourceName::Relay) {
            warning::relay_not_too_old(connection, bus)?;
        }
        warning::close_about_gone_sources(connection, bus)
    }

    /// [`Self::close_unrouted`] at start, then after each save of `metadata`.
    pub async fn follow(self, store: Store, bus: EventBus) {
        let mut chosen = self.chosen.clone();
        loop {
            let (routing, bus) = (self.clone(), bus.clone());
            let closed = store
                .call(move |connection| routing.close_unrouted(connection, &bus))
                .await;
            if let Err(error) = closed {
                tracing::warn!(%error, "metadata Warnings not closed");
            }
            if !chosen.changed().await {
                return;
            }
        }
    }
}

/// Every Metadata source behind one `MetadataSource`: every operation and the worker ask
/// it, and `routing` picks by Kind at each call. A call in flight keeps its source.
pub struct Sources {
    pub routing: Routing,
    pub tmdb: Arc<dyn MetadataSource>,
    pub tvdb: Arc<dyn MetadataSource>,
    pub relay: Arc<dyn MetadataSource>,
}

impl Sources {
    fn source(&self, name: MetadataSourceName) -> &dyn MetadataSource {
        match name {
            MetadataSourceName::Tmdb => self.tmdb.as_ref(),
            MetadataSourceName::Tvdb => self.tvdb.as_ref(),
            MetadataSourceName::Relay => self.relay.as_ref(),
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

    fn tvdb_id_by_slug<'a>(&'a self, slug: &'a str) -> BoxFuture<'a, Result<u64, OperationError>> {
        self.shows().tvdb_id_by_slug(slug)
    }

    fn tmdb_show<'a>(
        &'a self,
        ids: &'a ExternalIds,
    ) -> BoxFuture<'a, Result<Option<TitleMetadata>, OperationError>> {
        match self.routing.shows() {
            MetadataSourceName::Relay => self.relay.tmdb_show(ids),
            MetadataSourceName::Tvdb if self.tmdb.unusable().is_none() => self.tmdb.tmdb_show(ids),
            MetadataSourceName::Tvdb | MetadataSourceName::Tmdb => {
                std::future::ready(Ok(None)).boxed()
            }
        }
    }

    fn requests_sent(&self) -> u64 {
        self.tmdb.requests_sent() + self.tvdb.requests_sent() + self.relay.requests_sent()
    }

    fn search_lists_aliases(&self, kind: Kind) -> bool {
        self.of(kind).search_lists_aliases(kind)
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

/// TMDB finds no film by a TheTVDB id, so one with no other id is not found without a call.
pub(crate) fn tmdb_finds(kind: Kind, ids: &ExternalIds) -> Result<(), OperationError> {
    match ids {
        ExternalIds {
            tmdb_id: None,
            imdb_id: None,
            tvdb_id: Some(id),
        } if !kind.is_show() => Err(OperationError::new(
            ErrorKind::NotFound,
            format!("TMDB has no {kind} with tvdb_id {id}"),
        )),
        _ => Ok(()),
    }
}

/// Not found is an answer, not a failure.
pub(crate) fn found(
    looked_up: Result<TitleMetadata, OperationError>,
) -> Result<Option<TitleMetadata>, OperationError> {
    match looked_up {
        Ok(title) => Ok(Some(title)),
        Err(error) if error.kind == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// A source whose refusal or outage raises a `metadata_unavailable` Warning, closed by
/// its next answer. Not found, or a bad question, is an answer. A refusal that ends after
/// `routing` moved off the source raises nothing. Calls made before the first one after
/// a start ended are tried again while Unavailable with no Retry-After, after each of
/// `START_WAITS`: at a host's start the network comes up a moment after Bowerbird.
/// A source that is `unusable`, like one with no key set, is tried once: waiting
/// cannot fix it. A call cancelled mid-wait leaves the next call to wait again.
pub struct Watched {
    name: MetadataSourceName,
    source: Arc<dyn MetadataSource>,
    routing: Routing,
    store: Store,
    bus: EventBus,
    /// A call since the start has ended: later calls are tried once.
    first_call_done: AtomicBool,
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
            first_call_done: AtomicBool::new(false),
        }
    }

    async fn watch<T, F, Fut>(&self, call: F) -> Result<T, OperationError>
    where
        F: FnMut() -> Fut,
        Fut: Future<Output = Result<T, OperationError>>,
    {
        let waits: &[Duration] =
            if self.first_call_done.load(Ordering::Relaxed) || self.source.unusable().is_some() {
                &[]
            } else {
                &START_WAITS
            };
        let result = start::tried(self.name.label(), waits, unanswered, call).await;
        self.first_call_done.store(true, Ordering::Relaxed);
        self.saw(&result).await;
        result
    }

    async fn saw<T>(&self, result: &Result<T, OperationError>) {
        let too_old = self.source.too_old();
        let failed = match result {
            // `relay_too_old` says it; the own key's refusal still raises this one.
            Err(error) if too_old && error.hint.as_deref() == Some(TOO_OLD_HINT) => None,
            Err(error) if matches!(error.kind, ErrorKind::Unavailable | ErrorKind::Forbidden) => {
                Some(error)
            }
            _ => None,
        };
        let failed = failed.map(|error| {
            let message = format!("{}: {}", self.name.label(), error.message);
            let message = match &error.hint {
                Some(hint) => format!("{message} ({hint})"),
                None => message,
            };
            (error.message.clone(), message)
        });
        let (bus, name, routing) = (self.bus.clone(), self.name, self.routing.clone());
        // Asked on the one connection, so `close_unrouted` after a settings change either
        // sees these Warnings or this sees the new routing.
        let written = self
            .store
            .call(move |connection| {
                let routed = routing.routes(name);
                if name == MetadataSourceName::Relay {
                    if !too_old {
                        warning::relay_not_too_old(connection, &bus)?;
                    } else if routed {
                        let message =
                            format!("The relay serves only a newer Bowerbird: {TOO_OLD_REASON}");
                        warning::relay_too_old(
                            connection,
                            &bus,
                            TOO_OLD_REASON.to_owned(),
                            message,
                        )?;
                    }
                }
                match failed {
                    Some((reason, message)) if routed => {
                        warning::source_unavailable(connection, &bus, name, reason, message)
                    }
                    Some(_) => Ok(()),
                    None => warning::source_available(connection, &bus, name).map(|_| ()),
                }
            })
            .await;
        if let Err(error) = written {
            tracing::warn!(%error, source = %name, "metadata Warning not written");
        }
    }
}

/// What `relay_too_old` asks of the person, with the keys as Settings shows them.
const TOO_OLD_REASON: &str = "Update Bowerbird, or set `tmdb.api_key` and `tvdb.api_key`.";

/// Waiting out the start cannot clear a refusal that says when to ask again.
fn unanswered<T>(result: &Result<T, OperationError>) -> bool {
    matches!(result, Err(error) if error.unanswered())
}

impl MetadataSource for Watched {
    fn search<'a>(
        &'a self,
        query: &'a TitleQuery,
    ) -> BoxFuture<'a, Result<Vec<TitleMetadata>, OperationError>> {
        self.watch(|| self.source.search(query)).boxed()
    }

    fn lookup<'a>(
        &'a self,
        kind: Kind,
        ids: &'a ExternalIds,
    ) -> BoxFuture<'a, Result<TitleMetadata, OperationError>> {
        self.watch(move || self.source.lookup(kind, ids)).boxed()
    }

    fn tvdb_id_by_slug<'a>(&'a self, slug: &'a str) -> BoxFuture<'a, Result<u64, OperationError>> {
        self.watch(move || self.source.tvdb_id_by_slug(slug))
            .boxed()
    }

    fn tmdb_show<'a>(
        &'a self,
        ids: &'a ExternalIds,
    ) -> BoxFuture<'a, Result<Option<TitleMetadata>, OperationError>> {
        self.watch(move || self.source.tmdb_show(ids)).boxed()
    }

    fn requests_sent(&self) -> u64 {
        self.source.requests_sent()
    }

    fn search_lists_aliases(&self, kind: Kind) -> bool {
        self.source.search_lists_aliases(kind)
    }

    fn unusable(&self) -> Option<OperationError> {
        self.source.unusable()
    }

    fn calls_allowed(&self) -> Option<Frequency> {
        self.source.calls_allowed()
    }
}
