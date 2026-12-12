use std::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::access::{Access, is_magnet};
use crate::id::{IndexerId, ReleaseId};
use crate::title::ExternalIds;

/// One offering as an Indexer found it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Release {
    /// The same for every sighting: a hash of the Indexer and the name.
    pub id: ReleaseId,
    pub indexer_id: IndexerId,
    pub name: String,
    pub link: DownloadLink,
    pub bytes: Option<u64>,
    pub seeders: Option<u32>,
    /// Seeders plus leechers, as Torznab and Newznab count `peers`.
    pub peers: Option<u32>,
    /// RFC 3339, UTC.
    pub published_at: Option<String>,
    /// Newznab category numbers, after the Indexer's remapping.
    pub categories: Vec<u32>,
    /// What the Indexer says the Release is; often empty.
    pub ids: ExternalIds,
    /// The Indexer's page for it, for a person to look at.
    pub info_url: Option<String>,
}

/// Where a Release is fetched from: a magnet or a torrent URL, as stored and shown.
/// Each of its Indexer's secret values stands as a Secret marker; only [`Access::fill`]
/// puts them back, in the Indexer's fetch.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct DownloadLink(String);

impl DownloadLink {
    /// `raw` as the Indexer answered it, with each of `access`'s values marked.
    pub fn marked(raw: &str, access: &Access) -> Self {
        Self(access.mark(raw))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn is_magnet(&self) -> bool {
        is_magnet(&self.0)
    }
}

impl fmt::Display for DownloadLink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Debug for DownloadLink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("DownloadLink").field(&self.0).finish()
    }
}
