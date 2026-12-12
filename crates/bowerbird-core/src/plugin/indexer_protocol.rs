use std::collections::BTreeMap;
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

    /// Whether the worker follows this Indexer's Feed. One without is searched by the `missing_search` Schedule.
    fn has_feed(&self) -> bool {
        false
    }

    /// The least time between this Indexer's Feed polls, under the `feed_poll` Schedule.
    fn feed_interval_minutes(&self) -> Option<f64> {
        None
    }

    /// Its place among Indexers when Releases are otherwise equal: lower first, unset last.
    fn priority(&self) -> Option<u32> {
        None
    }

    /// One page of the Feed, newest Release first. `next` is `None` for the newest page,
    /// then the previous page's `next` handed back unchanged; a page without one is the
    /// last. How many pages a poll reads, and where it stops, is the engine's.
    fn feed_page<'a>(
        &'a self,
        next: Option<&'a PageToken>,
    ) -> BoxFuture<'a, Result<FeedPage, OperationError>> {
        let _ = next;
        future::ready(Ok(FeedPage::default())).boxed()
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

/// Where the next Feed page starts, as the Indexer said: an offset, a page number or a
/// site's own token. Only the Indexer that gave it reads it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct PageToken(pub serde_json::Value);

impl PageToken {
    /// A page number, for an Indexer that pages by number from 0.
    pub fn number(page: u32) -> Self {
        Self(serde_json::Value::from(page))
    }

    /// The page number this token holds; 0 for any other token.
    pub fn as_number(&self) -> u32 {
        self.0
            .as_u64()
            .and_then(|page| u32::try_from(page).ok())
            .unwrap_or(0)
    }
}

/// One Feed page: its Releases, newest first, where the next one starts, and the Listings
/// the contract check dropped from it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FeedPage {
    pub releases: Vec<Release>,
    pub next: Option<PageToken>,
    pub dropped: Dropped,
}

impl FeedPage {
    /// Page `page` of an Indexer that pages by number until a page comes back empty.
    pub fn numbered(page: u32, releases: Vec<Release>) -> Self {
        let next = (!releases.is_empty()).then(|| PageToken::number(page.saturating_add(1)));
        Self {
            releases,
            next,
            dropped: Dropped::default(),
        }
    }
}

crate::text_enum! {
    /// What made an Indexer failing. A site merely down (5xx, a timeout) is none of them.
    pub enum FailingCause ("failing cause") {
        /// It turned down a Release link: 401, 403.
        LinkRefused = "link_refused",
        /// It refused a Feed poll or search: 401, 403, a script's `signed_out`.
        Refused = "refused",
        /// Its script answered `changed`.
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
            Self::MostlyDropped => "most Listings dropped",
        }
    }
}

crate::text_enum! {
    /// Why the contract check dropped a Listing.
    #[derive(PartialOrd, Ord)]
    pub enum DropReason ("drop reason") {
        /// No `name`, or an empty one.
        NoName = "no_name",
        /// No `link`.
        NoLink = "no_link",
        /// A `link` that is neither a magnet nor an http(s) URL on the Indexer's hosts.
        BadLink = "bad_link",
        /// A Feed Listing with no `published_at`: the Cursor cannot stop on it.
        NoPublishedAt = "no_published_at",
        /// A `published_at` that is not RFC 3339.
        BadPublishedAt = "bad_published_at",
        /// `bytes` of 0 or less: 0 is refused, never "unknown".
        BadBytes = "bad_bytes",
        /// Negative `seeders` or `leechers`.
        BadPeers = "bad_peers",
        /// An `info_url` that is not an http(s) URL.
        BadInfoUrl = "bad_info_url",
        /// An `info_hash` that is not 40 hex digits.
        BadInfoHash = "bad_info_hash",
        /// A negative or non-finite `download_factor`, `upload_factor` or `seed_rule` value.
        BadNumber = "bad_number",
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
