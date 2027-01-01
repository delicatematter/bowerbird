//! Where each Indexer's Feed was left off, and the Releases it has shown.

use std::collections::HashSet;

use bowerbird_core::Release;
use bowerbird_core::date;
use bowerbird_core::id::{IndexerId, ReleaseId};
use bowerbird_core::plugin::{Dropped, FailingCause};
use bowerbird_core::store::{StoreError, record};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::same_file::plain;

/// The newest Release a complete poll processed: the next poll pages back to it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Cursor {
    pub release_id: ReleaseId,
    pub published_at: Option<String>,
}

/// One Indexer's Feed as the worker left it; Unix seconds.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct FeedRow {
    pub cursor: Option<Cursor>,
    #[serde(with = "date::stored_option")]
    pub polled_at: Option<i64>,
    pub error: Option<String>,
    #[serde(with = "date::stored_option")]
    pub succeeded_at: Option<i64>,
    pub seen: u32,
    pub matched: u32,
    pub dropped: Dropped,
    /// When the last poll that read the Feed did, if it could not page back to its Cursor.
    #[serde(with = "date::stored_option")]
    pub gap_opened_at: Option<i64>,
    /// While the last poll was refused for a spent daily quota, when that resets.
    #[serde(default, with = "date::stored_option")]
    pub quota_resets_at: Option<i64>,
    /// While the last poll was held back by a pause the site asked for, or by the Tracker's
    /// pace, when that ends.
    #[serde(default, with = "date::stored_option")]
    pub waits_until: Option<i64>,
    /// When it last started the staggered search.
    #[serde(default, with = "date::stored_option")]
    pub missing_searched_at: Option<i64>,
    /// The pages the last poll read; 0 before one did.
    #[serde(default)]
    pub pages: u32,
}

/// A Feed as stored; [`Feed`] adds what Config says of its Indexer.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct FeedRecord {
    pub indexer_id: IndexerId,
    pub row: FeedRow,
    /// Why the Indexer is failing, the last time it failed, and what made it: kept by
    /// [`failed`] and [`worked`], never by [`put`].
    pub failing: Option<String>,
    #[serde(with = "date::stored_option")]
    pub failed_at: Option<i64>,
    pub failing_cause: Option<FailingCause>,
    /// When the first of its calls since its last answer went unanswered: kept by
    /// [`unanswered`] and [`answered`].
    #[serde(default, with = "date::stored_option")]
    pub unanswered_since: Option<i64>,
    /// When the last of those calls did: a search it owes an answer waits [`RETRY_SECONDS`]
    /// from it.
    #[serde(default, with = "date::stored_option")]
    pub unanswered_at: Option<i64>,
    /// When the first of its calls since its last answer was asked to wait: kept by
    /// [`refused`] and [`answered`].
    #[serde(default, with = "date::stored_option")]
    pub refused_since: Option<i64>,
    /// When a Feed poll, search or link last worked: kept by [`worked`].
    #[serde(default, with = "date::stored_option")]
    pub worked_at: Option<i64>,
}

impl FeedRecord {
    /// Whether its Jobs wait rather than ask for links: it refused its key.
    pub fn turning_down_links(&self) -> bool {
        matches!(
            self.failing_cause,
            Some(FailingCause::LinkRefused | FailingCause::Refused)
        )
    }

    /// Whether the Tracker itself is failing, unanswered or asking every call to wait.
    pub fn has_failure(&self) -> bool {
        self.failing.is_some() || self.unanswered_since.is_some() || self.refused_since.is_some()
    }
}

/// What went right for an Indexer, which clears the causes it disproves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Worked {
    /// It handed over a Release link: the key works.
    Link,
    /// A Feed poll or search read its pages.
    Read,
}

impl Worked {
    fn clears(self, cause: FailingCause) -> bool {
        match self {
            Self::Link => matches!(cause, FailingCause::LinkRefused | FailingCause::Refused),
            // A Feed poll does not ask for links, so it cannot say they work.
            Self::Read => cause != FailingCause::LinkRefused,
        }
    }
}

/// An indexer's feed in `feed_list`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Feed {
    pub indexer_id: IndexerId,
    /// Whether the `new_releases` schedule follows it: without one, only an ask or a first search asks the
    /// indexer.
    pub has_feed: bool,
    /// RFC 3339, UTC.
    pub polled_at: Option<String>,
    /// Why the last poll failed; null once a later call worked.
    pub error: Option<String>,
    /// RFC 3339, UTC: when the daily quota that refused the last poll resets; null when none
    /// did. The feed waits for it, which is no failure.
    pub quota_resets_at: Option<String>,
    /// RFC 3339, UTC: when the pause or pace that held back the last poll ends; null when none
    /// did. The feed waits for it, which is no failure.
    pub waits_until: Option<String>,
    /// Why the indexer is failing, for any cause.
    pub failing: Option<String>,
    /// RFC 3339, UTC: since when its feed polls and searches have gone unanswered; null
    /// once one answers.
    pub unanswered_since: Option<String>,
    /// RFC 3339, UTC: when a feed poll, search or link last worked; null while none has.
    pub worked_at: Option<String>,
    /// New releases the last poll read, and how many of those started a job; null when it
    /// read nothing: it failed or waits.
    pub seen: Option<u32>,
    pub matched: Option<u32>,
    /// Listings the last poll's contract check dropped, by reason; an adapter that drops
    /// many is out of step with its site.
    pub dropped: Dropped,
    /// Whether the last poll that read the feed may have missed releases: it could not page back
    /// to the newest one of the poll before, and moved on.
    pub gap_open: bool,
    /// RFC 3339, UTC.
    pub gap_opened_at: Option<String>,
}

/// What a poll read from its pages, newest first.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Read {
    pub releases: Vec<Release>,
    /// Of those, the ones the site dates ahead of now.
    pub ahead: HashSet<ReleaseId>,
    /// The Cursor, or a Release older than it, turned up.
    pub reached: bool,
    /// The ids of `releases`.
    known: HashSet<ReleaseId>,
}

impl Read {
    /// Takes one page: stops at the Cursor or at a Release published before it, so a
    /// Cursor the Indexer has since dropped still ends the poll. One of `ahead`, dated ahead
    /// of now, may stand above newer ones for days, so it stops nothing. `end_seen`: an
    /// earlier poll read the page's last Release, so with that one ahead too the rest is
    /// known. Returns whether to read the next page.
    pub fn page(
        &mut self,
        page: Vec<Release>,
        ahead: &HashSet<ReleaseId>,
        end_seen: bool,
        cursor: Option<&Cursor>,
    ) -> bool {
        let Some(last) = page.last() else {
            return false;
        };
        let known_from_here = end_seen && ahead.contains(&last.id);
        for release in page {
            if ahead.contains(&release.id) {
                self.ahead.insert(release.id.clone());
            } else if let Some(cursor) = cursor {
                let older = match (&release.published_at, &cursor.published_at) {
                    (Some(at), Some(since)) => at < since,
                    _ => false,
                };
                if release.id == cursor.release_id || older {
                    self.reached = true;
                    return false;
                }
            }
            if self.known.insert(release.id.clone()) {
                self.releases.push(release);
            }
        }
        self.reached |= known_from_here;
        !known_from_here
    }

    /// The Cursor for the next poll: the newest Release read that is not dated ahead. With
    /// none, `before` stands, or the first read when there was none.
    pub fn cursor(&self, before: Option<Cursor>) -> Option<Cursor> {
        let of = |release: &Release| Cursor {
            release_id: release.id.clone(),
            published_at: release.published_at.clone(),
        };
        (self.releases.iter())
            .find(|release| !self.ahead.contains(&release.id))
            .map(of)
            .or(before)
            .or_else(|| self.releases.first().map(of))
    }

    /// Seconds nothing read, if the poll at `now` did not reach its Cursor: from `last_read`,
    /// the last good poll, to the oldest Release read, or to `now` if none is dated.
    pub fn missed(&self, last_read: i64, now: i64) -> i64 {
        let oldest = (self.releases.iter())
            .filter_map(|release| date::seconds(release.published_at.as_deref()?))
            .min();
        oldest.unwrap_or(now).saturating_sub(last_read)
    }
}

const TEXT_TIME: &str = "strftime('%Y-%m-%dT%H:%M:%SZ', ?, 'unixepoch')";

/// The one write of a Feed. Callers read, change and write the body outside a
/// transaction: safe only while the store runs calls one at a time on one connection.
fn write(connection: &Connection, feed: &FeedRecord) -> Result<(), StoreError> {
    record::put(
        connection,
        "feed",
        "indexer_id",
        feed.indexer_id.as_str(),
        feed,
    )
}

pub(crate) fn get(
    connection: &Connection,
    indexer_id: &IndexerId,
) -> Result<FeedRecord, StoreError> {
    let stored = record::get(connection, "feed", "indexer_id", indexer_id.as_str())?;
    Ok(stored.unwrap_or_else(|| FeedRecord {
        indexer_id: indexer_id.clone(),
        row: FeedRow::default(),
        failing: None,
        failed_at: None,
        failing_cause: None,
        unanswered_since: None,
        unanswered_at: None,
        refused_since: None,
        worked_at: None,
    }))
}

/// Records a call at `now` that went unanswered, `at` by the clock its searches wait on.
/// Returns since when none has answered.
pub(crate) fn unanswered(
    connection: &Connection,
    indexer_id: &IndexerId,
    now: i64,
    at: i64,
) -> Result<i64, StoreError> {
    let mut stored = get(connection, indexer_id)?;
    let since = *stored.unanswered_since.get_or_insert(now);
    stored.unanswered_at = Some(at);
    write(connection, &stored)?;
    Ok(since)
}

/// Records a call at `now` the site asked to wait. Once every call was for `lasting` seconds,
/// the Tracker is unanswered since the first, which is returned.
pub(crate) fn refused(
    connection: &Connection,
    indexer_id: &IndexerId,
    now: i64,
    lasting: i64,
) -> Result<Option<i64>, StoreError> {
    let mut stored = get(connection, indexer_id)?;
    let since = *stored.refused_since.get_or_insert(now);
    let due = now.saturating_sub(since) >= lasting;
    if due {
        stored.unanswered_since.get_or_insert(since);
    }
    write(connection, &stored)?;
    Ok(due.then_some(since))
}

/// Records an answer. Returns whether calls had gone unanswered before it.
pub(crate) fn answered(
    connection: &Connection,
    indexer_id: &IndexerId,
) -> Result<bool, StoreError> {
    let mut stored = get(connection, indexer_id)?;
    let unanswered = stored.unanswered_since.take().is_some();
    stored.unanswered_at = None;
    if stored.refused_since.take().is_some() || unanswered {
        write(connection, &stored)?;
    }
    Ok(unanswered)
}

/// Records that the Indexer is failing for `cause` at `now`.
pub(crate) fn failed(
    connection: &Connection,
    indexer_id: &IndexerId,
    cause: FailingCause,
    reason: &str,
    now: i64,
) -> Result<(), StoreError> {
    let mut stored = get(connection, indexer_id)?;
    stored.failing = Some(reason.to_owned());
    stored.failed_at = Some(now);
    stored.failing_cause = Some(cause);
    write(connection, &stored)
}

/// Records a call that worked at `now`, and clears whatever [`failed`] recorded if `worked`
/// disproves its cause, and the last poll's error with it. Returns whether there was one to
/// clear, and whether anything else a page shows changed: its first call that worked, or that
/// error.
pub(crate) fn worked(
    connection: &Connection,
    indexer_id: &IndexerId,
    worked: Worked,
    now: i64,
) -> Result<(bool, bool), StoreError> {
    let mut stored = get(connection, indexer_id)?;
    let first = stored.worked_at.replace(now).is_none();
    let clears = stored
        .failing_cause
        .is_some_and(|cause| worked.clears(cause));
    if clears {
        clear_failing(&mut stored);
    }
    // A link says nothing of a Feed that still fails for another cause.
    let read_again =
        (worked == Worked::Read || stored.failing.is_none()) && stored.row.error.take().is_some();
    write(connection, &stored)?;
    Ok((clears, first || read_again))
}

/// Clears what its calls came to: the Indexer left Config, so one added again under its name
/// starts clean, or it calls its site with other values, of which they say nothing.
pub(crate) fn forget_calls(
    connection: &Connection,
    indexer_id: &IndexerId,
) -> Result<(), StoreError> {
    let mut stored = get(connection, indexer_id)?;
    stored.unanswered_since = None;
    stored.unanswered_at = None;
    stored.refused_since = None;
    stored.worked_at = None;
    stored.row.error = None;
    clear_failing(&mut stored);
    write(connection, &stored)
}

/// Deletes the feed's row, so a Tracker added again under its name is a new one: the first read
/// of its feed starts the search of everything missing (BEHAVIORS.md 3.2).
pub fn forget_feed(connection: &Connection, indexer_id: &IndexerId) -> Result<(), StoreError> {
    record::delete(connection, "feed", "indexer_id", indexer_id.as_str())?;
    Ok(())
}

fn clear_failing(stored: &mut FeedRecord) {
    stored.failing = None;
    stored.failed_at = None;
    stored.failing_cause = None;
}

pub(crate) fn put(
    connection: &Connection,
    indexer_id: &IndexerId,
    feed: &FeedRow,
) -> Result<(), StoreError> {
    let mut stored = get(connection, indexer_id)?;
    stored.row = feed.clone();
    write(connection, &stored)
}

/// Every Feed the worker has polled, by Indexer.
pub(crate) fn all(connection: &Connection) -> Result<Vec<FeedRecord>, StoreError> {
    let mut statement =
        connection.prepare("SELECT indexer_id, body FROM feed ORDER BY indexer_id")?;
    let found = statement
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut feeds = Vec::new();
    for (id, body) in found {
        feeds.push(record::decode("feed", &id, &body)?);
    }
    Ok(feeds)
}

/// Of `releases`, those no Feed showed before, once each.
pub(crate) fn unseen(
    connection: &Connection,
    releases: Vec<Release>,
) -> Result<Vec<Release>, StoreError> {
    let mut statement = connection.prepare("SELECT 1 FROM release_seen WHERE release_id = ?1")?;
    let mut new = Vec::new();
    let mut ids = HashSet::new();
    for release in releases {
        if ids.insert(release.id.clone()) && !statement.exists([release.id.as_str()])? {
            new.push(release);
        }
    }
    Ok(new)
}

/// Whether a Feed showed the Release before.
pub(crate) fn is_seen(connection: &Connection, release_id: &ReleaseId) -> Result<bool, StoreError> {
    let mut statement = connection.prepare("SELECT 1 FROM release_seen WHERE release_id = ?1")?;
    Ok(statement.exists([release_id.as_str()])?)
}

/// Seconds a Release a Feed showed is remembered, so a later poll does not judge it again.
pub(crate) const SEEN_FOR: i64 = 14 * 86_400;

/// Remembers `releases` as seen at `now`, and forgets what was seen before `forget_before`.
pub(crate) fn see(
    connection: &Connection,
    releases: &[ReleaseId],
    now: i64,
    forget_before: i64,
) -> Result<(), StoreError> {
    for table in ["release_seen", "feed_release"] {
        connection.execute(
            &format!("DELETE FROM {table} WHERE seen_at < {TEXT_TIME}"),
            [forget_before],
        )?;
    }
    let mut statement = connection.prepare(&format!(
        "INSERT INTO release_seen (release_id, seen_at) VALUES (?, {TEXT_TIME})
         ON CONFLICT DO NOTHING"
    ))?;
    for id in releases {
        statement.execute((id.as_str(), now))?;
    }
    Ok(())
}

/// Keeps `releases`, for [`released`].
pub(crate) fn keep_released(
    connection: &Connection,
    releases: &[Release],
    now: i64,
) -> Result<(), StoreError> {
    let mut statement = connection.prepare(&format!(
        "INSERT OR REPLACE INTO feed_release (release_id, name, seen_at, body)
         VALUES (?, ?, {TEXT_TIME}, ?)"
    ))?;
    for release in releases {
        let body = serde_json::to_string(release)?;
        statement.execute((release.id.as_str(), plain(&release.name), now, body))?;
    }
    Ok(())
}

/// The kept Releases whose name [`plain`] writes as `name`.
pub(crate) fn released(connection: &Connection, name: &str) -> Result<Vec<Release>, StoreError> {
    let mut statement =
        connection.prepare("SELECT release_id, body FROM feed_release WHERE name = ?1")?;
    let rows = statement
        .query_map([name], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    (rows.into_iter())
        .map(|(id, body)| record::decode("feed_release", &id, &body))
        .collect()
}

#[cfg(test)]
mod tests {
    use bowerbird_core::{DownloadLink, ExternalIds};

    use super::*;

    fn release(name: &str, published_at: &str) -> Release {
        let indexer = IndexerId::new("feed");
        Release {
            id: ReleaseId::of(&indexer, name),
            indexer_id: indexer,
            name: name.into(),
            link: DownloadLink::marked("magnet:?", &bowerbird_core::Access::default()),
            bytes: None,
            seeders: None,
            peers: None,
            published_at: Some(published_at.into()),
            ids: ExternalIds::default(),
            info_url: None,
            info_hash: None,
            category_language: None,
            added_dub: None,
            category: None,
            site_id: None,
        }
    }

    fn cursor(release: &Release) -> Cursor {
        Cursor {
            release_id: release.id.clone(),
            published_at: release.published_at.clone(),
        }
    }

    fn names(read: &Read) -> Vec<&str> {
        read.releases.iter().map(|r| r.name.as_str()).collect()
    }

    #[test]
    fn a_feed_stored_before_unanswered_since_decodes() {
        let body = r#"{"indexer_id":"feed","row":{"cursor":null,"polled_at":"2026-12-14T23:00:00Z",
            "error":"timed out","succeeded_at":null,"seen":0,"matched":0,"dropped":{},
            "gap_opened_at":null},"failing":null,"failed_at":null,"failing_cause":null}"#;
        let stored: FeedRecord = record::decode("feed", "feed", body).unwrap();
        assert_eq!(
            (stored.unanswered_since, stored.refused_since),
            (None, None)
        );
        assert_eq!(stored.row.waits_until, None);
    }

    #[test]
    fn pages_back_to_the_cursor() {
        let c = release("c", "2026-12-11T10:00:00Z");
        let pages = [
            vec![
                release("f", "2026-12-11T13:00:00Z"),
                release("e", "2026-12-11T12:00:00Z"),
            ],
            vec![release("d", "2026-12-11T11:00:00Z"), c.clone()],
            vec![release("b", "2026-12-11T09:00:00Z")],
        ];
        let mut read = Read::default();
        let mut asked = 0;
        for page in pages {
            asked += 1;
            if !read.page(page, &HashSet::new(), false, Some(&cursor(&c))) {
                break;
            }
        }
        assert_eq!(asked, 2, "stops on the page with the cursor");
        assert!(read.reached);
        assert_eq!(names(&read), ["f", "e", "d"]);
    }

    #[test]
    fn a_cursor_the_indexer_dropped_ends_at_an_older_release() {
        let gone = release("gone", "2026-12-11T10:00:00Z");
        let mut read = Read::default();
        let page = vec![
            release("new", "2026-12-11T11:00:00Z"),
            release("old", "2026-12-11T09:00:00Z"),
        ];
        assert!(!read.page(page, &HashSet::new(), false, Some(&cursor(&gone))));
        assert!(read.reached);
        assert_eq!(names(&read), ["new"]);
    }

    #[test]
    fn running_out_of_pages_before_the_cursor_is_not_reaching_it() {
        let c = release("c", "2026-12-11T10:00:00Z");
        let mut read = Read::default();
        assert!(read.page(
            vec![release("e", "2026-12-11T12:00:00Z")],
            &HashSet::new(),
            false,
            Some(&cursor(&c))
        ));
        assert!(
            !read.page(Vec::new(), &HashSet::new(), false, Some(&cursor(&c))),
            "an empty page ends it"
        );
        assert!(!read.reached);
        assert_eq!(names(&read), ["e"]);
    }

    #[test]
    fn what_a_gap_missed_ends_at_the_oldest_release_read() {
        let at = |time: &str| date::seconds(&format!("2026-12-11T{time}:00Z")).unwrap();
        let dated = |time: &str| release(time, &format!("2026-12-11T{time}:00Z"));
        let undated = || Release {
            published_at: None,
            ..release("undated", "")
        };
        let cases = [
            ("dated", vec![dated("19:00"), dated("11:30")], 90),
            ("the oldest undated", vec![dated("11:30"), undated()], 90),
            ("none dated", vec![undated()], 600),
            ("nothing read", vec![], 600),
        ];
        for (case, releases, minutes) in cases {
            let read = Read {
                releases,
                ..Read::default()
            };
            let missed = read.missed(at("10:00"), at("20:00"));
            assert_eq!(missed, minutes * 60, "{case}");
        }
    }
}
