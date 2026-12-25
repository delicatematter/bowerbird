//! Where the relay keeps its own answers, whichever place that is. An answer is a row with a
//! fixed end, written once: reading one writes nothing.

use std::collections::BTreeMap;
use std::pin::Pin;

use hyper::body::Bytes;
use serde::{Deserialize, Serialize};

pub mod files;
pub mod object;

/// One stored row, as a JSON line and then the body: a file on disk, and the body of a call to
/// the Durable Object (`deploy/relay/worker/answers.ts` reads and writes the same).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Head {
    /// The path and query it answers: `/film/tmdb/1`.
    pub key: String,
    /// The Titles the answer holds, each by its key: the edge's `Cache-Tag`.
    pub tags: Vec<String>,
    /// Unix seconds just before the upstream was asked.
    pub asked_at: u64,
    pub expires_at: u64,
    /// On an id lookup, which has no body: the key of the Title the id names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub names: Option<String>,
    /// TheTVDB's ids of a show's seasons and episodes: its change feed names these alone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub seasons: Vec<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub episodes: Vec<u64>,
    /// The body's bytes.
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub head: Head,
    /// The answer, gzipped.
    pub body: Bytes,
}

impl Row {
    pub fn to_bytes(&self) -> Result<Vec<u8>, StoreError> {
        let mut bytes = serde_json::to_vec(&self.head).map_err(|e| StoreError(e.to_string()))?;
        bytes.push(b'\n');
        bytes.extend_from_slice(&self.body);
        Ok(bytes)
    }

    /// `None` when it is not a whole row.
    pub fn parse(bytes: &Bytes) -> Option<Self> {
        let newline = bytes.iter().position(|b| *b == b'\n')?;
        let head: Head = serde_json::from_slice(&bytes[..newline]).ok()?;
        let body = bytes.slice(newline + 1..);
        (u64::try_from(body.len()).ok()? == head.size).then_some(Self { head, body })
    }
}

/// What a change feed names. Each record comes with a time in Unix seconds: a row asked for at
/// or after it holds the change already.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Changes {
    /// By key.
    pub titles: BTreeMap<String, u64>,
    /// By TheTVDB's ids.
    pub seasons: BTreeMap<u64, u64>,
    pub episodes: BTreeMap<u64, u64>,
}

impl Changes {
    pub fn is_empty(&self) -> bool {
        self.titles.is_empty() && self.seasons.is_empty() && self.episodes.is_empty()
    }
}

/// How far one upstream's change feed is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Position {
    /// Every change before this Unix second is applied, edge copies included.
    pub through: u64,
    /// When the last whole read began.
    pub ran_at: u64,
}

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct StoreError(pub String);

pub type Answered<'a, T> = Pin<Box<dyn Future<Output = Result<T, StoreError>> + Send + 'a>>;

pub trait Store: Send + Sync {
    /// The row under `key`, unless it has ended by `now`.
    fn read<'a>(&'a self, key: &'a str, now: u64) -> Answered<'a, Option<Row>>;
    fn write(&self, row: Row) -> Answered<'_, ()>;
    /// Deletes each stored row that `changes` names, and its edge copies.
    fn drop_changed(&self, changes: Changes) -> Answered<'_, ()>;
    /// By upstream.
    fn positions(&self) -> Answered<'_, BTreeMap<String, Position>>;
    /// `position` holds once the edge copies of every row dropped so far are gone.
    fn reached<'a>(&'a self, upstream: &'a str, position: Position) -> Answered<'a, ()>;
    /// Ends every row by `until`, and every edge copy now.
    fn shorten(&self, until: u64) -> Answered<'_, ()>;
    /// Deletes the rows that have ended by `now`, and their edge copies.
    fn sweep(&self, now: u64) -> Answered<'_, ()>;
    /// What the rows take on this machine's disk.
    fn bytes(&self) -> u64;
}
