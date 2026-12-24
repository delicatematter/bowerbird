//! Feed Releases Decide turned down, or passed over, for a Title with an open Want. Without
//! them, a Release Sonarr or Radarr took that a Feed showed and Bowerbird passed on reads as
//! never seen.

use crate::id::{IndexerId, ReleaseId, TitleId};
use crate::{DownloadLink, ExternalIds, Language, Release, date};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use crate::store::{StoreError, record};

/// Seconds a Feed reject is kept: as long as a Feed's Release ids (`feed::SEEN_FOR`).
pub const KEPT_FOR: i64 = 14 * 86_400;

/// Rows kept per Title; the oldest go first.
pub const PER_TITLE: u32 = 200;

/// What `release_explain` needs to judge the Release again, and what finds it: its
/// Tracker, links and name. No verdict but
/// `passed_over`, `not_listed` and `not_loaded`: the rest is judged at read time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeedReject {
    pub title_id: TitleId,
    pub release_id: ReleaseId,
    pub indexer_id: IndexerId,
    pub name: String,
    pub bytes: Option<u64>,
    pub seeders: Option<u32>,
    /// Secrets stand as markers, as in every stored Release.
    pub link: DownloadLink,
    pub info_url: Option<String>,
    #[serde(default)]
    pub category_language: Option<Language>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added_dub: Option<Language>,
    /// The ids its Tracker gave: a Release in another language matches the Title by them.
    #[serde(default, skip_serializing_if = "ExternalIds::is_empty")]
    pub ids: ExternalIds,
    #[serde(with = "date::stored")]
    pub seen_at: i64,
    /// Its Tracker is not used for the Title: Decide never judged it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub passed_over: bool,
    /// It names a season or episode the source did not list, even when looked up again at
    /// the poll. A later judgment cannot tell, since the source may list it by then.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub not_listed: bool,
    /// Decide took it, and the Title's Media path was not loaded.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub not_loaded: bool,
}

impl FeedReject {
    pub fn of(title_id: &TitleId, release: &Release, seen_at: i64) -> Self {
        Self {
            title_id: title_id.clone(),
            release_id: release.id.clone(),
            indexer_id: release.indexer_id.clone(),
            name: release.name.clone(),
            bytes: release.bytes,
            seeders: release.seeders,
            link: release.link.clone(),
            info_url: release.info_url.clone(),
            category_language: release.category_language,
            added_dub: release.added_dub,
            ids: release.ids.clone(),
            seen_at,
            passed_over: false,
            not_listed: false,
            not_loaded: false,
        }
    }

    /// A Release of a Tracker not used for the Title.
    pub fn passed_over(title_id: &TitleId, release: &Release, seen_at: i64) -> Self {
        Self {
            passed_over: true,
            ..Self::of(title_id, release, seen_at)
        }
    }

    /// A Release for a season or episode the source does not list.
    pub fn not_listed(title_id: &TitleId, release: &Release, seen_at: i64) -> Self {
        Self {
            not_listed: true,
            ..Self::of(title_id, release, seen_at)
        }
    }

    /// A Release Decide took for a Title whose Media path was not loaded.
    pub fn not_loaded(title_id: &TitleId, release: &Release, seen_at: i64) -> Self {
        Self {
            not_loaded: true,
            ..Self::of(title_id, release, seen_at)
        }
    }
}

/// Keeps `rejects`; one kept before stays as it was. Then drops each Title's oldest past
/// [`PER_TITLE`].
pub fn keep(connection: &Connection, rejects: &[FeedReject]) -> Result<(), StoreError> {
    let mut insert = connection.prepare(
        "INSERT INTO feed_reject (title_id, release_id, seen_at, body) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT DO NOTHING",
    )?;
    let mut titles: Vec<&TitleId> = Vec::new();
    for reject in rejects {
        insert.execute((
            &reject.title_id,
            &reject.release_id,
            date::timestamp(reject.seen_at),
            record::encode(reject)?,
        ))?;
        if !titles.contains(&&reject.title_id) {
            titles.push(&reject.title_id);
        }
    }
    let mut trim = connection.prepare(
        "DELETE FROM feed_reject WHERE title_id = ?1 AND release_id NOT IN (
             SELECT release_id FROM feed_reject WHERE title_id = ?1
             ORDER BY seen_at DESC, release_id DESC LIMIT ?2)",
    )?;
    for title_id in titles {
        trim.execute((title_id, PER_TITLE))?;
    }
    Ok(())
}

/// Every Feed reject kept for the Title, newest first.
pub fn for_title(
    connection: &Connection,
    title_id: &TitleId,
) -> Result<Vec<FeedReject>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT release_id, body FROM feed_reject WHERE title_id = ?1
         ORDER BY seen_at DESC, release_id DESC",
    )?;
    let rows = statement
        .query_map([title_id], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    rows.into_iter()
        .map(|(id, body)| record::decode("feed_reject", &id, &body))
        .collect()
}

/// Deletes up to `limit` Feed rejects seen before `before` (Unix seconds); returns how many.
pub fn prune(connection: &mut Connection, before: i64, limit: u32) -> Result<u64, StoreError> {
    let deleted = connection.execute(
        "DELETE FROM feed_reject WHERE rowid IN (
             SELECT rowid FROM feed_reject
             WHERE seen_at < strftime('%Y-%m-%dT%H:%M:%SZ', ?1, 'unixepoch') LIMIT ?2)",
        (before, limit),
    )?;
    Ok(deleted as u64)
}

#[cfg(test)]
mod tests {
    use crate::{Access, ExternalIds};

    use super::*;

    fn store() -> Connection {
        let connection = Connection::open_in_memory().unwrap();
        connection
            .execute_batch(include_str!("tables.sql"))
            .unwrap();
        connection
    }

    fn reject(title: &TitleId, name: &str, seen_at: i64) -> FeedReject {
        let indexer_id = IndexerId::new("tracker");
        let release = Release {
            id: ReleaseId::of(&indexer_id, name),
            indexer_id,
            name: name.into(),
            link: DownloadLink::marked("https://tracker.example/dl/1", &Access::default()),
            bytes: Some(1_500_000_000),
            seeders: Some(12),
            peers: None,
            published_at: None,
            ids: ExternalIds::default(),
            info_url: Some("https://tracker.example/t/1".into()),
            info_hash: None,
            category_language: None,
            added_dub: None,
            category: None,
            site_id: None,
        };
        FeedReject::of(title, &release, seen_at)
    }

    fn names(connection: &Connection, title: &TitleId) -> Vec<String> {
        for_title(connection, title)
            .unwrap()
            .into_iter()
            .map(|reject| reject.name)
            .collect()
    }

    #[test]
    fn a_title_keeps_its_newest_up_to_the_cap() {
        let c = store();
        let a = TitleId::generate();
        let b = TitleId::generate();
        let many: Vec<_> = (0..PER_TITLE + 5)
            .map(|n| reject(&a, &format!("Show.S01E{n:03}"), i64::from(n)))
            .collect();
        keep(&c, &many).unwrap();
        keep(&c, &[reject(&b, "Film.2020", 0)]).unwrap();
        let kept = names(&c, &a);
        assert_eq!(kept.len(), PER_TITLE as usize);
        assert_eq!(kept.first().map(String::as_str), Some("Show.S01E204"));
        assert_eq!(kept.last().map(String::as_str), Some("Show.S01E005"));
        assert_eq!(names(&c, &b), ["Film.2020"], "another Title's stay");
    }

    #[test]
    fn a_release_kept_again_stays_as_first_kept() {
        let c = store();
        let a = TitleId::generate();
        keep(&c, &[reject(&a, "Film.2020", 10)]).unwrap();
        keep(&c, &[reject(&a, "Film.2020", 20)]).unwrap();
        let kept = for_title(&c, &a).unwrap();
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].seen_at, 10);
    }

    #[test]
    fn passed_over_is_kept_and_a_body_without_it_reads_as_judged() {
        let c = store();
        let a = TitleId::generate();
        let judged = reject(&a, "Judged", 10);
        let passed = FeedReject {
            passed_over: true,
            ..reject(&a, "Passed", 20)
        };
        keep(&c, &[judged.clone(), passed]).unwrap();
        let kept = for_title(&c, &a).unwrap();
        assert!(kept[0].passed_over && !kept[1].passed_over);
        let body = serde_json::to_value(&judged).unwrap();
        assert!(body.get("passed_over").is_none(), "{body}");
        let read: FeedReject = serde_json::from_value(body).unwrap();
        assert!(!read.passed_over);
    }

    #[test]
    fn prune_deletes_only_what_was_seen_before() {
        let mut c = store();
        let a = TitleId::generate();
        keep(&c, &[reject(&a, "Old", 100), reject(&a, "New", 200)]).unwrap();
        assert_eq!(prune(&mut c, 200, 500).unwrap(), 1);
        assert_eq!(names(&c, &a), ["New"]);
    }
}
