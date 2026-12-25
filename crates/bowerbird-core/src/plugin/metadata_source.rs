use futures::future::BoxFuture;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub use bowerbird_upstream::metadata_types::metadata::{
    EpisodeOrder, EpisodeOrderName, OrderedEpisode, PartMetadata, Rating, ReleaseDates, ShowStatus,
    ShowType, TitleFacts, TitleMetadata,
};

use crate::frequency::Frequency;
use crate::operation::{ErrorKind, OperationError};
use crate::text_enum;
use crate::title::{ExternalIds, Kind};

/// Title to Parts and release dates.
pub trait MetadataSource: Send + Sync {
    /// Best match first.
    fn search<'a>(
        &'a self,
        query: &'a TitleQuery,
    ) -> BoxFuture<'a, Result<Vec<TitleMetadata>, OperationError>>;

    /// `not_found` when no Title of this Kind has these ids. The Kind picks the
    /// catalog: a source may number films and shows separately.
    fn lookup<'a>(
        &'a self,
        kind: Kind,
        ids: &'a ExternalIds,
    ) -> BoxFuture<'a, Result<TitleMetadata, OperationError>>;

    /// TheTVDB's id of the show its site links by `slug` (`thetvdb.com/series/<slug>`).
    /// `not_found` when no show has it; with no call from a source that reads no slug.
    fn tvdb_id_by_slug<'a>(&'a self, slug: &'a str) -> BoxFuture<'a, Result<u64, OperationError>> {
        let refused = OperationError::new(
            ErrorKind::NotFound,
            format!("this source reads no TheTVDB slug: {slug}"),
        );
        Box::pin(std::future::ready(Err(refused)))
    }

    /// The show as TMDB lists it, when shows come from TheTVDB; `None` when they do not, or
    /// TMDB cannot be asked or has no such show.
    fn tmdb_show<'a>(
        &'a self,
        _ids: &'a ExternalIds,
    ) -> BoxFuture<'a, Result<Option<TitleMetadata>, OperationError>> {
        Box::pin(std::future::ready(Ok(None)))
    }

    /// Requests sent past the cache since start: what the Call budget spends.
    fn requests_sent(&self) -> u64;

    /// Whether a search result for `kind` lists its aliases, so `find` needs no lookup for them.
    fn search_lists_aliases(&self, _kind: Kind) -> bool {
        false
    }

    /// The refusal every call would get before asking anyone, such as a missing key.
    fn unusable(&self) -> Option<OperationError> {
        None
    }

    /// Its Rate limit's `calls` now; `None` without one.
    fn calls_allowed(&self) -> Option<Frequency> {
        None
    }

    /// Every address of a relay refuses this Bowerbird as too old. Its own Warning,
    /// `relay_too_old`, says so, in place of `metadata_unavailable`. Only `Relay` says yes.
    fn too_old(&self) -> bool {
        false
    }
}

tokio::task_local! {
    static PAST_THE_CACHE: ();
}

/// Runs `call` with every Metadata source asking its service, never its File cache; what
/// comes back is still cached. A task-local, so no trait or layer between carries a flag;
/// a task spawned inside drops it.
pub async fn past_the_cache<F: Future>(call: F) -> F::Output {
    PAST_THE_CACHE.scope((), call).await
}

/// Whether the running call is inside [`past_the_cache`].
pub fn is_past_the_cache() -> bool {
    PAST_THE_CACHE.try_with(|()| ()).is_ok()
}

text_enum! {
    /// Which service a Metadata source asks.
    pub enum MetadataSourceName ("metadata source") {
        /// The Movie Database: films and shows.
        Tmdb = "tmdb",
        /// TheTVDB, read with your key: shows.
        Tvdb = "tvdb",
        /// A relay: TMDB for films, TheTVDB for shows.
        Relay = "relay",
    }
}

impl MetadataSourceName {
    /// As people call it.
    pub fn label(self) -> &'static str {
        match self {
            Self::Tmdb => "TMDB",
            Self::Tvdb => "TheTVDB",
            Self::Relay => "Relay",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TitleQuery {
    pub kind: Kind,
    pub name: String,
    pub year: Option<u16>,
}
