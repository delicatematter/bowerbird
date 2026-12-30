use std::collections::{BTreeMap, HashSet};
use std::fmt;

use futures::future::BoxFuture;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::Span;
use crate::access::FilledLink;
use crate::id::{IndexerId, ReleaseId};
use crate::operation::OperationError;
use crate::release::Release;
use crate::title::{ExternalIds, Kind, Title};
use crate::want::SearchWait;

/// How often a Feed is polled, and the calls one poll makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FeedPace {
    pub every: Span,
    /// The pages the last poll read.
    pub pages: u32,
}

/// Each Indexer's [`FeedPace`]; `None` while its Feed is not polled.
pub trait FeedPaces: Send + Sync {
    fn of<'a>(&'a self, indexer: &'a IndexerId) -> BoxFuture<'a, Option<FeedPace>>;
}

/// How an Indexer turns a query into Releases. One value per configured Indexer: it holds
/// that Indexer's URL and key and stamps its `IndexerId` on every Release.
pub trait IndexerProtocol: Send + Sync {
    fn search<'a>(
        &'a self,
        query: &'a SearchQuery,
    ) -> BoxFuture<'a, Result<Vec<Release>, OperationError>>;

    /// The Search terms `search` sends for `query`. `None` when the Indexer names none.
    fn search_terms<'a>(&'a self, _query: &'a SearchQuery) -> BoxFuture<'a, Option<String>> {
        Box::pin(async { None })
    }

    /// Whether the worker follows this Indexer's Feed. One without is asked only by an ask or a first search.
    fn has_feed(&self) -> bool;

    /// Whether its Feed's Releases count for `title`.
    fn used_for(&self, title: &Title) -> bool;

    /// Whether a search for `title` asks it: used for it, and its site has a search. One with
    /// a Feed alone is never asked, nor counted as asked.
    fn searched_for(&self, title: &Title) -> bool;

    /// The points it adds to a Release of a Title of `kind`.
    fn points(&self, kind: Kind) -> i64;

    /// While its daily quota is spent, when it resets, Unix seconds. Calls nothing.
    fn quota_resets_at(&self) -> BoxFuture<'_, Option<i64>> {
        Box::pin(async { None })
    }

    /// While it takes no search: a pause the site asked for, no free turn soon, its daily
    /// quota spent, or what is left kept for its Feed. Calls nothing.
    fn search_wait(&self) -> BoxFuture<'_, Option<SearchWait>> {
        Box::pin(async { None })
    }

    /// One page of the Feed, newest Release first. `next` is `None` for the newest page,
    /// then the previous page's `next` handed back unchanged; a page without one is the
    /// last. How many pages a poll reads, and where it stops, is the engine's.
    fn feed_page<'a>(
        &'a self,
        next: Option<&'a PageToken>,
    ) -> BoxFuture<'a, Result<FeedPage, OperationError>>;

    /// The Release's link fetched under this Indexer's Rate limit and sign-in, its Secret
    /// markers filled: the only place they are. `forbidden` when the Indexer turns the link
    /// down (401, 403), so its Jobs wait; `invalid_input` refuses the Release; `unavailable`
    /// is tried again, and refuses it in the end. The message becomes a Refusal's reason and names no Release.
    fn fetch_link<'a>(
        &'a self,
        release: &'a Release,
    ) -> BoxFuture<'a, Result<FetchedLink, OperationError>>;
}

/// Where the next feed page starts, as the indexer said: an offset, a page number or a
/// site's own token. Only the indexer that gave it reads it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct PageToken(pub serde_json::Value);

/// One Feed page: its Releases, newest first, where the next one starts, and the Listings
/// the contract check dropped from it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FeedPage {
    pub releases: Vec<Release>,
    /// Of `releases`, those the site dates ahead of now: their place in the list does not say
    /// how new they are.
    pub ahead: HashSet<ReleaseId>,
    pub next: Option<PageToken>,
    pub dropped: Dropped,
}

crate::text_enum! {
    /// What made an Indexer failing. A site merely down (5xx, a timeout) is none of them.
    pub enum FailingCause ("failing cause") {
        /// It turned down a Release link: 401, 403.
        LinkRefused = "link_refused",
        /// It refused a Feed poll or search: 401, 403, an Adapter's `signed_out`.
        Refused = "refused",
        /// Its Adapter answered `changed` or failed on its own, or a page came back with a
        /// 4xx but 401, 403, 408 and 429 (trackers.md, "One rule for when a Tracker is
        /// failing").
        Changed = "changed",
        /// The contract check dropped most of a page.
        MostlyDropped = "mostly_dropped",
    }
}

impl FailingCause {
    /// A few words for its Warning.
    pub fn words(self) -> &'static str {
        match self {
            Self::LinkRefused => "links refused",
            Self::Refused => "signed out",
            Self::Changed => "site changed",
            Self::MostlyDropped => "most listings dropped",
        }
    }
}

crate::text_enum! {
    /// Why the contract check dropped a listing.
    #[derive(PartialOrd, Ord)]
    pub enum DropReason ("drop reason") {
        /// No `name`, or an empty one.
        NoName = "no_name",
        /// A `name` over 1,000 characters.
        BadName = "bad_name",
        /// No `link`.
        NoLink = "no_link",
        /// A `link` that is neither a magnet nor an http(s) URL, leaves the Indexer's hosts
        /// with a key or for an internal address, holds a key no marker stands for under a name its Adapter's `plain_params` lacks,
        /// holds a line break or other control character, or is over 8,192 bytes.
        BadLink = "bad_link",
        /// A Feed Listing with no `published_at`: the Cursor cannot stop on it.
        NoPublishedAt = "no_published_at",
        /// A `published_at` that is not RFC 3339.
        BadPublishedAt = "bad_published_at",
        /// `bytes` of 0 or less: 0 is refused, never "unknown".
        BadBytes = "bad_bytes",
        /// Negative `seeders` or `leechers`.
        BadPeers = "bad_peers",
        /// An `info_url` that is not an http(s) URL, or holds a key as a `link` may not.
        BadInfoUrl = "bad_info_url",
        /// An `info_hash` that is not 40 hex digits.
        BadInfoHash = "bad_info_hash",
    }
}

/// Listings dropped by the contract check, counted by reason.
pub type Dropped = BTreeMap<DropReason, u32>;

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

/// What the search stage asks every indexer. A protocol uses the ids when its indexer
/// supports them and falls back to the name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SearchQuery {
    pub kind: Kind,
    pub name: String,
    pub year: Option<u16>,
    pub ids: ExternalIds,
    /// Leave out for a film.
    #[serde(default)]
    pub season: Option<u32>,
    #[serde(default)]
    pub number: Option<u32>,
    /// A daily show's part, `YYYY-MM-DD`, searched instead of its season and number.
    #[serde(default)]
    pub air_date: Option<String>,
    /// An anime part's number counting across seasons.
    #[serde(default)]
    pub absolute: Option<u32>,
}
