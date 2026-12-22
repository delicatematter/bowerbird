use std::fmt;
use std::fmt::Write as _;
use std::str::FromStr;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::access::{Access, is_magnet};
use crate::id::{IndexerId, ReleaseId};
use crate::language::Language;
use crate::plugin::ClientDownloadId;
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
    /// Seeders plus leechers.
    pub peers: Option<u32>,
    /// RFC 3339, UTC.
    pub published_at: Option<String>,
    /// What the Indexer says the Release is; often empty.
    pub ids: ExternalIds,
    /// The Indexer's page for it, for a person to look at.
    pub info_url: Option<String>,
    /// Lowercase, when the Indexer gives it.
    #[serde(default)]
    pub info_hash: Option<InfoHash>,
    /// The audio language its Category states, as Tracker Three's `_hun` ones do. Held beside those
    /// the name states.
    #[serde(default)]
    pub category_language: Option<Language>,
    /// The language its Tracker marks only as a dub added to the original, as Tracker Three marks
    /// Hungarian: a Release stating that one alone holds the original too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added_dub: Option<Language>,
    /// The Tracker category it was listed under, as the Tracker names it: Tracker Three's `hd_dub`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    /// The Tracker's own id for the torrent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub site_id: Option<String>,
}

/// A torrent's v1 id: SHA-1 of its `info` dictionary, lowercase hex as qBittorrent
/// reports `hash`.
#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(try_from = "String", into = "String")]
#[schemars(with = "String")]
pub struct InfoHash(String);

#[derive(Debug, thiserror::Error)]
#[error("{0:?} is not 40 hex digits")]
pub struct InvalidInfoHash(String);

impl FromStr for InfoHash {
    type Err = InvalidInfoHash;

    /// 40 hex digits in either case.
    fn from_str(hex: &str) -> Result<Self, InvalidInfoHash> {
        if hex.len() == 40 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            Ok(Self(hex.to_ascii_lowercase()))
        } else {
            Err(InvalidInfoHash(hex.to_owned()))
        }
    }
}

impl TryFrom<String> for InfoHash {
    type Error = InvalidInfoHash;

    fn try_from(hex: String) -> Result<Self, InvalidInfoHash> {
        hex.parse()
    }
}

impl From<InfoHash> for String {
    fn from(hash: InfoHash) -> Self {
        hash.0
    }
}

impl From<[u8; 20]> for InfoHash {
    fn from(bytes: [u8; 20]) -> Self {
        let mut hex = String::with_capacity(40);
        for byte in bytes {
            let _ = write!(hex, "{byte:02x}");
        }
        Self(hex)
    }
}

impl InfoHash {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<InfoHash> for ClientDownloadId {
    fn from(hash: InfoHash) -> Self {
        ClientDownloadId::new(hash.0)
    }
}

/// Where a Release is fetched from: a magnet or a torrent URL, as stored and shown.
/// Each of its Indexer's secret values stands as a Secret marker; only [`Access::fill`]
/// puts them back, in the Indexer's fetch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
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
