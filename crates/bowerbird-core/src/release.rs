use std::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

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

/// Where a download client fetches the Release: a magnet or a URL to a torrent file.
/// Prowlarr puts its API key in these URLs, so `Debug` hides it; never log one.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct DownloadLink(String);

impl DownloadLink {
    pub fn new(raw: impl Into<String>) -> Self {
        Self(raw.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for DownloadLink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("DownloadLink(..)")
    }
}
