use std::fmt;
use std::fmt::Write as _;
use std::str::FromStr;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::access::{Access, is_magnet};
use crate::id::{ReleaseId, TrackerId};
use crate::language::Language;
use crate::plugin::ClientDownloadId;
use crate::title::ExternalIds;

/// One offering as a tracker found it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Release {
    /// The same for every sighting: a hash of the tracker and the name.
    pub id: ReleaseId,
    pub tracker_id: TrackerId,
    pub name: String,
    pub link: DownloadLink,
    pub bytes: Option<u64>,
    pub seeders: Option<u32>,
    /// Seeders plus leechers.
    pub peers: Option<u32>,
    /// RFC 3339, UTC.
    #[schemars(with = "Option<crate::Timestamp>")]
    pub published_at: Option<String>,
    /// What the tracker says the release is; often empty.
    pub ids: ExternalIds,
    /// The tracker's page for it, for a person to look at.
    pub info_url: Option<String>,
    /// Lowercase, when the tracker gives it.
    #[serde(default)]
    pub info_hash: Option<InfoHash>,
    /// The audio language its category states, as one ending in `_hun` may. Held beside
    /// those the name states.
    #[serde(default)]
    pub category_language: Option<Language>,
    /// The language its tracker marks only as a dub added to the original, as some mark
    /// Hungarian: a release stating that one alone holds the original too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added_dub: Option<Language>,
    /// The tracker category it was listed under, as the tracker names it, such as `film_hun`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    /// The tracker's own id for the torrent.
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

/// Where a release is fetched from: a magnet or a torrent URL, as stored and shown.
/// Each of its tracker's secret values stands as a secret marker; only [`Access::fill`]
/// puts them back, in the tracker's fetch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct DownloadLink(String);

impl DownloadLink {
    /// `raw` as the Tracker answered it, with each of `access`'s values marked.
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
