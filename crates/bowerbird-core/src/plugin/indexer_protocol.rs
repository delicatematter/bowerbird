use futures::FutureExt as _;
use futures::future::{self, BoxFuture};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::operation::OperationError;
use crate::release::Release;
use crate::title::{ExternalIds, Kind};

/// How an Indexer turns a query into Releases. One value per configured Indexer: it holds
/// that Indexer's URL and key and stamps its `IndexerId` on every Release.
pub trait IndexerProtocol: Send + Sync {
    fn search<'a>(
        &'a self,
        query: &'a SearchQuery,
    ) -> BoxFuture<'a, Result<Vec<Release>, OperationError>>;

    /// Whether the worker follows this Indexer's Feed. One without is searched daily.
    fn has_feed(&self) -> bool {
        false
    }

    /// This Indexer's own poll interval, over `indexers.feed_interval_minutes`.
    fn feed_interval_minutes(&self) -> Option<f64> {
        None
    }

    /// Its place among Indexers when Releases are otherwise equal: lower first, unset last.
    fn priority(&self) -> Option<u32> {
        None
    }

    /// One page of the Feed, newest Release first; page 0 is the newest. An empty page
    /// means there is no more.
    fn feed_page(&self, page: u32) -> BoxFuture<'_, Result<Vec<Release>, OperationError>> {
        let _ = page;
        future::ready(Ok(Vec::new())).boxed()
    }
}

/// What the Search stage asks every Indexer. A protocol uses the ids when its Indexer
/// supports them and falls back to the name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SearchQuery {
    pub kind: Kind,
    pub name: String,
    pub year: Option<u16>,
    pub ids: ExternalIds,
    /// The Part of a show searched for; all `None` for a film.
    #[serde(default)]
    pub season: Option<u32>,
    #[serde(default)]
    pub number: Option<u32>,
    /// A daily show's Part, `YYYY-MM-DD`, searched instead of its season and number.
    #[serde(default)]
    pub air_date: Option<String>,
    /// An anime Part's number counting across seasons, as its releases are named.
    #[serde(default)]
    pub absolute: Option<u32>,
}
