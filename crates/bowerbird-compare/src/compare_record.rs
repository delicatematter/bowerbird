use std::collections::HashMap;
use std::fmt::Write as _;

use crate::import::ImportSource;
use bowerbird_core::date;
use bowerbird_core::store::{StoreError, record};
use rusqlite::{Connection, OptionalExtension as _};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

/// What a Sonarr or Radarr did, from one record of its history: the least the comparison
/// needs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompareRecord {
    pub kind: RecordKind,
    #[serde(with = "date::stored")]
    pub at: i64,
    /// Their `sourceTitle`.
    pub release_name: String,
    /// Their Quality's name, e.g. `WEBDL-1080p`.
    pub quality: Option<String>,
    /// Their `size`: a grab's Release, or the file imported or deleted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes: Option<u64>,
    pub part: ComparedPart,
    /// Their indexer's name, as they call it.
    pub indexer: Option<String>,
    /// The site's own id or link, for matching a Release Bowerbird stored.
    pub guid: Option<LinkHash>,
    pub info_url: Option<LinkHash>,
    /// Their download client's id for the download.
    pub download_id: Option<String>,
    /// What found a grab's Release.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grabbed_from: Option<GrabbedFrom>,
    /// The custom format score their history gives a grab or an import.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub score: Option<i64>,
}

/// A link of theirs, only to tell whether it equals one of ours: a key can sit anywhere in a
/// link, so the link itself is never stored. A row an older build stored holds the link, which
/// becomes its hash as it is read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "String")]
pub struct LinkHash(String);

impl LinkHash {
    const PREFIX: &str = "sha256:";

    /// Its secret parameters' values and user-info are left out of the hash: a short one could
    /// be guessed from it.
    pub fn of(link: &str) -> Self {
        let link = bowerbird_http::redact_names(&without_user_info(link));
        let mut hash = Self::PREFIX.to_owned();
        for byte in Sha256::digest(link.as_bytes()) {
            let _ = write!(hash, "{byte:02x}");
        }
        Self(hash)
    }
}

impl From<String> for LinkHash {
    fn from(stored: String) -> Self {
        if stored.starts_with(Self::PREFIX) {
            Self(stored)
        } else {
            Self::of(&stored)
        }
    }
}

fn without_user_info(link: &str) -> String {
    let Some((scheme, rest)) = link.split_once("://") else {
        return link.to_owned();
    };
    let host_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, path) = rest.split_at(host_end);
    let host = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    format!("{scheme}://{host}{path}")
}

bowerbird_core::text_enum! {
    /// What found their grabbed Release: their `releaseSource`.
    pub enum GrabbedFrom ("grabbed from") {
        /// Their RSS sync: `Rss`.
        Feed = "feed",
        /// Their own search, run by them or asked by a person: `Search`, `UserInvokedSearch`.
        Search = "search",
        /// A person picked it from their list: `InteractiveSearch`.
        Pick = "pick",
        /// Pushed to them from outside: `ReleasePush`.
        Push = "push",
    }
}

impl GrabbedFrom {
    fn of(release_source: &str) -> Option<Self> {
        Some(match release_source {
            "Rss" => Self::Feed,
            "Search" | "UserInvokedSearch" => Self::Search,
            "InteractiveSearch" => Self::Pick,
            "ReleasePush" => Self::Push,
            _ => return None,
        })
    }
}

bowerbird_core::text_enum! {
    pub enum RecordKind ("record kind") {
        Grabbed = "grabbed",
        Imported = "imported",
        Failed = "failed",
        /// Their file deleted for an upgrade.
        Deleted = "deleted",
    }
}

/// The ids both sides hold for a film or an episode.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema, Hash)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ComparedPart {
    Film {
        tmdb_id: u64,
    },
    Episode {
        tvdb_id: u64,
        season: u32,
        number: u32,
    },
}

/// One record of `/api/v3/history/since`, only the fields read.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TheirRecord {
    pub(crate) id: i64,
    event_type: String,
    date: String,
    source_title: String,
    #[serde(default)]
    quality: Option<TheirQuality>,
    #[serde(default)]
    download_id: Option<String>,
    #[serde(default)]
    data: HashMap<String, serde_json::Value>,
    #[serde(default)]
    series: Option<TheirSeries>,
    #[serde(default)]
    episode: Option<TheirEpisode>,
    #[serde(default)]
    movie: Option<TheirMovie>,
}

#[derive(Debug, Deserialize)]
struct TheirQuality {
    quality: TheirQualityName,
}

#[derive(Debug, Deserialize)]
struct TheirQualityName {
    name: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TheirSeries {
    tvdb_id: Option<u64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TheirEpisode {
    season_number: u32,
    episode_number: u32,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TheirMovie {
    tmdb_id: Option<u64>,
}

impl TheirRecord {
    pub(crate) fn at(&self) -> Option<i64> {
        // They write whole seconds in UTC, as the store does (`STJUtcConverter`).
        date::seconds(&self.date)
    }

    /// None for what the comparison reads nothing from: a rename, an ignored download, a
    /// folder imported by hand, a file deleted for another reason, or a record whose film or
    /// show they no longer know.
    pub(crate) fn kept(self) -> Option<CompareRecord> {
        let data = |key: &str| {
            let value = self.data.get(key)?.as_str()?.trim();
            (!value.is_empty()).then(|| value.to_owned())
        };
        let kind = match self.event_type.as_str() {
            "grabbed" => RecordKind::Grabbed,
            "downloadFolderImported" => RecordKind::Imported,
            "downloadFailed" => RecordKind::Failed,
            "episodeFileDeleted" | "movieFileDeleted" if data("reason")? == "Upgrade" => {
                RecordKind::Deleted
            }
            _ => return None,
        };
        let part = match (&self.movie, &self.series, &self.episode) {
            (Some(movie), _, _) => ComparedPart::Film {
                tmdb_id: movie.tmdb_id.filter(|id| *id > 0)?,
            },
            (None, Some(series), Some(episode)) => ComparedPart::Episode {
                tvdb_id: series.tvdb_id.filter(|id| *id > 0)?,
                season: episode.season_number,
                number: episode.episode_number,
            },
            _ => return None,
        };
        let link = |key: &str| data(key).map(|link| LinkHash::of(&link));
        Some(CompareRecord {
            kind,
            at: self.at()?,
            quality: self.quality.as_ref().map(|q| q.quality.name.clone()),
            bytes: data("size").and_then(|size| size.parse().ok()),
            part,
            indexer: data("indexer"),
            guid: link("guid"),
            info_url: link("nzbInfoUrl"),
            download_id: self.download_id.clone().filter(|id| !id.is_empty()),
            grabbed_from: data("releaseSource").as_deref().and_then(GrabbedFrom::of),
            score: data("customFormatScore").and_then(|score| score.parse().ok()),
            release_name: self.source_title,
        })
    }
}

/// Where `source`'s next read starts from, first set to `now`, and whether its history has
/// answered before.
pub(crate) fn read_to(
    connection: &Connection,
    source: ImportSource,
    now: i64,
) -> Result<(i64, bool), StoreError> {
    connection.execute(
        "INSERT INTO compare_read (source, read_to) VALUES (?1, ?2) ON CONFLICT DO NOTHING",
        (source.as_str(), date::timestamp(now)),
    )?;
    let read_to: String = connection.query_row(
        "SELECT read_to FROM compare_read WHERE source = ?1",
        [source.as_str()],
        |row| row.get(0),
    )?;
    let answered = connection
        .query_row(
            "SELECT 1 FROM compare_last_read WHERE source = ?1",
            [source.as_str()],
            |_| Ok(()),
        )
        .optional()?
        .is_some();
    Ok((date::seconds(&read_to).unwrap_or(now), answered))
}

/// Keeps the records not kept before, moves the read point to `newest`, the newest record
/// read, kept or not, and the last read to `read_at`; in one transaction, so a stop between
/// them never happens. How many were new or gained their size.
pub(crate) fn keep(
    connection: &mut Connection,
    source: ImportSource,
    records: &[(i64, CompareRecord)],
    newest: Option<i64>,
    read_at: i64,
) -> Result<usize, StoreError> {
    let transaction = connection.transaction()?;
    let mut new = 0;
    {
        // A record kept before `bytes` or `grabbed_from` was read gains it when read again.
        let mut insert = transaction.prepare(
            "INSERT INTO compare_record (source, id, body) VALUES (?1, ?2, ?3)
             ON CONFLICT DO UPDATE SET body = excluded.body
             WHERE (json_extract(compare_record.body, '$.bytes') IS NULL
                     AND json_extract(excluded.body, '$.bytes') IS NOT NULL)
                 OR (json_extract(compare_record.body, '$.grabbed_from') IS NULL
                     AND json_extract(excluded.body, '$.grabbed_from') IS NOT NULL)",
        )?;
        for (id, kept) in records {
            new += insert.execute((source.as_str(), id, record::encode(kept)?))?;
        }
    }
    if let Some(newest) = newest {
        transaction.execute(
            "UPDATE compare_read SET read_to = ?2 WHERE source = ?1",
            (source.as_str(), date::timestamp(newest)),
        )?;
    }
    transaction.execute(
        "INSERT INTO compare_last_read (source, read_at) VALUES (?1, ?2)
         ON CONFLICT (source) DO UPDATE SET read_at = excluded.read_at",
        (source.as_str(), date::timestamp(read_at)),
    )?;
    transaction.commit()?;
    Ok(new)
}

/// When `source`'s history last answered, and its read point; each absent until set.
pub(crate) fn last_read(
    connection: &Connection,
    source: ImportSource,
) -> Result<(Option<i64>, Option<i64>), StoreError> {
    let at = |sql: &str| -> Result<Option<i64>, StoreError> {
        let at: Option<String> = connection
            .query_row(sql, [source.as_str()], |row| row.get(0))
            .optional()?;
        Ok(at.as_deref().and_then(date::seconds))
    };
    Ok((
        at("SELECT read_at FROM compare_last_read WHERE source = ?1")?,
        at("SELECT read_to FROM compare_read WHERE source = ?1")?,
    ))
}

/// Compares `source` from `now` on, once an Import has read it whole and unless it is compared
/// already. Whether it was set.
pub(crate) fn compare_from(
    connection: &Connection,
    source: ImportSource,
    now: i64,
) -> Result<bool, StoreError> {
    let set = connection.execute(
        "INSERT INTO compare_from (source, compared_from)
         SELECT source, ?2 FROM compare_cutoff_read WHERE source = ?1
         ON CONFLICT DO NOTHING",
        (source.as_str(), date::timestamp(now)),
    )?;
    Ok(set > 0)
}

/// From when `source`'s grabs are compared; none while Bowerbird cannot judge them yet.
pub(crate) fn compared_from(
    connection: &Connection,
    source: ImportSource,
) -> Result<Option<i64>, StoreError> {
    let from: Option<String> = connection
        .query_row(
            "SELECT compared_from FROM compare_from WHERE source = ?1",
            [source.as_str()],
            |row| row.get(0),
        )
        .optional()?;
    Ok(from.as_deref().and_then(date::seconds))
}

/// Every record kept of `source`, by id.
pub fn list(
    connection: &Connection,
    source: ImportSource,
) -> Result<Vec<(i64, CompareRecord)>, StoreError> {
    let mut statement =
        connection.prepare("SELECT id, body FROM compare_record WHERE source = ?1 ORDER BY id")?;
    let rows = statement
        .query_map([source.as_str()], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    rows.into_iter()
        .map(|(id, body)| {
            Ok((
                id,
                record::decode("compare_record", &id.to_string(), &body)?,
            ))
        })
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "tests")]
mod tests {
    use super::*;

    fn grabbed(guid: &str) -> CompareRecord {
        let record: TheirRecord = serde_json::from_value(serde_json::json!({
            "id": 1, "date": "2026-12-10T08:00:00Z", "eventType": "grabbed",
            "sourceTitle": "Paper.Lanterns.2025", "movie": {"tmdbId": 910101},
            "data": {"guid": guid, "nzbInfoUrl": guid, "downloadUrl": guid},
        }))
        .unwrap();
        record.kept().unwrap()
    }

    /// Whatever its length and wherever it sits, no key of a link is stored, nor the link.
    #[test]
    fn a_link_is_stored_as_its_hash_alone() {
        for link in [
            "https://t.example/dl/k3y/5001",
            "https://t.example/download/5001.made0up1made0up1",
            "https://t.example/details?id=5001&passkey=k3y",
            "https://t.example/details?id=5001&u=k3y",
            "https://me:k3y@t.example/details?id=5001",
            "k3y",
        ] {
            let record = grabbed(link);
            let stored = serde_json::to_string(&record).unwrap();
            for part in ["k3y", "made0up1", "t.example", "5001"] {
                assert!(!stored.contains(part), "{link}: {stored}");
            }
            assert_eq!(record.guid, Some(LinkHash::of(link)));
            assert_eq!(record.info_url, record.guid);
            let read: CompareRecord = serde_json::from_str(&stored).unwrap();
            assert_eq!(read, record, "{link}");
        }
    }

    #[test]
    fn a_links_secret_does_not_change_its_hash() {
        let hash = |link: &str| LinkHash::of(link);
        let plain = hash("https://t.example/details?id=5001");
        assert_eq!(hash("https://me:k3y@t.example/details?id=5001"), plain);
        assert_ne!(hash("https://t.example/details?id=5002"), plain);
        assert_eq!(
            hash("https://t.example/details?id=5001&passkey=k3y"),
            hash("https://t.example/details?id=5001&passkey=other")
        );
        // An `@` after the host is no user-info.
        assert_ne!(hash("https://t.example/a@b"), hash("https://b"));
    }

    /// A row stored before links were hashed reads as the same record stored now.
    #[test]
    fn a_row_holding_a_link_still_reads() {
        let link = "https://t.example/details?id=5001";
        let mut old = serde_json::to_value(grabbed(link)).unwrap();
        old["guid"] = link.into();
        old["info_url"] = link.into();
        old["download_url"] = link.into();
        let read: CompareRecord = serde_json::from_value(old).unwrap();
        assert_eq!(read, grabbed(link));
    }
}
