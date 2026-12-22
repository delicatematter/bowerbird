use std::collections::HashMap;

use crate::import::ImportSource;
use bowerbird_core::date;
use bowerbird_core::store::{StoreError, record};
use rusqlite::{Connection, OptionalExtension as _};
use serde::{Deserialize, Serialize};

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
    /// The site's own id or link, for matching a Release Bowerbird stored; secret
    /// parameters redacted, and none where another part looks like a key.
    pub guid: Option<String>,
    pub info_url: Option<String>,
    /// Their download client's id for the download.
    pub download_id: Option<String>,
    /// What found a grab's Release.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grabbed_from: Option<GrabbedFrom>,
    /// The custom format score their history gives a grab or an import.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub score: Option<i64>,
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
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
        // A key can sit in a link's path, where no name gives it away.
        let link = |key: &str| {
            data(key)
                .map(|link| bowerbird_http::redact_names(&link))
                .filter(|link| bowerbird_http::key_runs(link, &[]).is_empty())
        };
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
/// answered before. The first call also marks when reading began.
pub(crate) fn read_to(
    connection: &Connection,
    source: ImportSource,
    now: i64,
) -> Result<(i64, bool), StoreError> {
    connection.execute(
        "INSERT INTO compare_read (source, read_to) VALUES (?1, ?2) ON CONFLICT DO NOTHING",
        (source.as_str(), date::timestamp(now)),
    )?;
    connection.execute(
        "INSERT INTO compare_began (source, began_at) VALUES (?1, ?2) ON CONFLICT DO NOTHING",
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

    #[test]
    fn a_link_that_looks_to_hold_a_key_is_not_kept() {
        let kept = |guid: &str| {
            let record: TheirRecord = serde_json::from_value(serde_json::json!({
                "id": 1, "date": "2026-12-10T08:00:00Z", "eventType": "grabbed",
                "sourceTitle": "Paper.Lanterns.2025", "movie": {"tmdbId": 910101},
                "data": {"guid": guid, "downloadUrl": "https://t.example/dl/made0up1made0up1"},
            }))
            .unwrap();
            let record = record.kept().unwrap();
            assert!(!serde_json::to_string(&record).unwrap().contains("made0up1"));
            record.guid
        };
        assert_eq!(
            kept("https://t.example/download/5001.made0up1made0up1"),
            None
        );
        assert_eq!(
            kept("https://t.example/details?id=5001&key=made0up1made0up1"),
            None
        );
        let plain = "https://t.example/torrents/paper-lanterns-2025-2160p.5001";
        assert_eq!(kept(plain).as_deref(), Some(plain));
        // An info hash is the Release's own.
        let hash = "0a1b2c3d".repeat(5);
        assert_eq!(kept(&hash), Some(hash));
    }
}
