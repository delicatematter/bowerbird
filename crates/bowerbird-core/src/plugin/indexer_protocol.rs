use std::fmt;

use futures::FutureExt as _;
use futures::future::{self, BoxFuture};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::access::{Access, FilledLink};
use crate::operation::{ErrorKind, OperationError};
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

    /// The Release's link fetched under this Indexer's Rate limit and sign-in, its Secret
    /// markers filled: the only place they are. `forbidden` when the Indexer turns the link
    /// down (401, 403), so its Jobs wait; `invalid_input` refuses the Release; `unavailable`
    /// retries. The message becomes a Refusal's reason and names no Release.
    ///
    /// The default passes on a magnet with no marker, and fetches nothing.
    fn fetch_link<'a>(
        &'a self,
        release: &'a Release,
    ) -> BoxFuture<'a, Result<FetchedLink, OperationError>> {
        let fetched = if release.link.is_magnet() {
            Access::default()
                .fill(&release.link)
                .map(FetchedLink::Magnet)
        } else {
            Err(OperationError::new(
                ErrorKind::InvalidInput,
                "this Indexer cannot fetch a torrent link",
            ))
        };
        future::ready(fetched).boxed()
    }
}

/// A Release's link once its Indexer fetched it: what a Download client adds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FetchedLink {
    Torrent(TorrentFile),
    Magnet(FilledLink),
}

/// A torrent file's bytes. `Debug` gives only its length: a private tracker's file holds
/// the passkey in its announce URL.
#[derive(Clone, PartialEq, Eq)]
pub struct TorrentFile(pub Vec<u8>);

impl fmt::Debug for TorrentFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "TorrentFile({} bytes)", self.0.len())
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
