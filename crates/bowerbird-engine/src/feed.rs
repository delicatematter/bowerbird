//! Where each Indexer's Feed was left off, and the Releases it has shown.

use std::collections::HashSet;

use bowerbird_core::Release;
use bowerbird_core::id::{IndexerId, ReleaseId};
use bowerbird_core::plugin::{Dropped, FailingCause};
use bowerbird_store::StoreError;
use rusqlite::{Connection, OptionalExtension};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The newest Release a complete poll processed: the next poll pages back to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Cursor {
    pub release_id: ReleaseId,
    pub published_at: Option<String>,
}

/// One Indexer's Feed as the worker left it; Unix seconds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct FeedRow {
    pub cursor: Option<Cursor>,
    pub polled_at: Option<i64>,
    pub error: Option<String>,
    pub succeeded_at: Option<i64>,
    pub seen: u32,
    pub matched: u32,
    pub dropped: Dropped,
    pub gap_opened_at: Option<i64>,
}

/// A stored Feed, with the times `feed_list` shows as the store keeps them.
#[derive(Debug, Clone)]
pub(crate) struct Stored {
    pub indexer_id: IndexerId,
    pub row: FeedRow,
    pub polled_at: Option<String>,
    pub succeeded_at: Option<String>,
    pub gap_opened_at: Option<String>,
    /// Why the Indexer is failing, the last time it failed, and what made it: kept by
    /// [`failed`] and [`worked`], never by [`put`].
    pub failing: Option<String>,
    pub failed_at: Option<i64>,
    pub failing_cause: Option<FailingCause>,
}

impl Stored {
    /// Whether its Jobs wait rather than ask for links: it refused its key.
    pub fn turning_down_links(&self) -> bool {
        matches!(
            self.failing_cause,
            Some(FailingCause::LinkRefused | FailingCause::Refused)
        )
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
            // A Feed poll does not ask for links, so it cannot say they work (#382).
            Self::Read => cause != FailingCause::LinkRefused,
        }
    }
}

/// An Indexer's Feed in `feed_list`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Feed {
    pub indexer_id: IndexerId,
    /// Whether the `feed_poll` Schedule follows it; an Indexer without one is searched by
    /// the `missing_search` Schedule.
    pub has_feed: bool,
    /// The Indexer's own least wait between polls; absent, every `feed_poll` run polls it.
    pub interval_minutes: Option<f64>,
    /// RFC 3339, UTC.
    pub polled_at: Option<String>,
    /// Why the last poll failed; the Indexer counts as having no usable Feed meanwhile.
    pub error: Option<String>,
    /// Why the Indexer turns down Release links; its Jobs wait.
    pub link_error: Option<String>,
    /// Why the Indexer is failing, for any cause; its `indexer_failing` Warning says since
    /// when.
    pub failing: Option<String>,
    /// New Releases the last poll read, and how many of those started a Job.
    pub seen: u32,
    pub matched: u32,
    /// Listings the last poll's contract check dropped, by reason; a script that drops
    /// many is out of step with its site.
    pub dropped: Dropped,
    /// Whether a poll missed Releases recently, so the comb is catching up.
    pub gap_open: bool,
    /// RFC 3339, UTC.
    pub gap_opened_at: Option<String>,
}

/// What a poll read from its pages, newest first.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Read {
    pub releases: Vec<Release>,
    /// The Cursor, or a Release older than it, turned up.
    pub reached: bool,
}

impl Read {
    /// Takes one page: stops at the Cursor or at a Release published before it, so a
    /// Cursor the Indexer has since dropped still ends the poll. Returns whether to read
    /// the next page.
    pub fn page(&mut self, page: Vec<Release>, cursor: Option<&Cursor>) -> bool {
        if page.is_empty() {
            return false;
        }
        for release in page {
            if let Some(cursor) = cursor {
                let older = match (&release.published_at, &cursor.published_at) {
                    (Some(at), Some(since)) => at < since,
                    _ => false,
                };
                if release.id == cursor.release_id || older {
                    self.reached = true;
                    return false;
                }
            }
            if !self.releases.iter().any(|known| known.id == release.id) {
                self.releases.push(release);
            }
        }
        true
    }
}

const COLUMNS: &str = "indexer_id, cursor, cursor_published_at, unixepoch(polled_at), error,
    unixepoch(succeeded_at), seen, matched, unixepoch(gap_opened_at), polled_at,
    succeeded_at, gap_opened_at, failing, unixepoch(failed_at), dropped, failing_cause";

const TEXT_TIME: &str = "strftime('%Y-%m-%dT%H:%M:%SZ', ?, 'unixepoch')";

fn stored(row: &rusqlite::Row<'_>) -> rusqlite::Result<Stored> {
    let cursor: Option<ReleaseId> = row.get(1)?;
    let published_at: Option<String> = row.get(2)?;
    // Written only by `put`; unreadable is as good as none.
    let dropped: Option<String> = row.get(14)?;
    let dropped = dropped
        .and_then(|json| serde_json::from_str(&json).ok())
        .unwrap_or_default();
    // Written only by `failed`; unreadable is as good as a refusal.
    let cause: Option<String> = row.get(15)?;
    let failing_cause = cause.map(|cause| {
        cause
            .parse::<FailingCause>()
            .unwrap_or(FailingCause::Refused)
    });
    Ok(Stored {
        indexer_id: IndexerId::new(row.get::<_, String>(0)?),
        row: FeedRow {
            cursor: cursor.map(|release_id| Cursor {
                release_id,
                published_at,
            }),
            polled_at: row.get(3)?,
            error: row.get(4)?,
            succeeded_at: row.get(5)?,
            seen: row.get(6)?,
            matched: row.get(7)?,
            dropped,
            gap_opened_at: row.get(8)?,
        },
        polled_at: row.get(9)?,
        succeeded_at: row.get(10)?,
        gap_opened_at: row.get(11)?,
        failing: row.get(12)?,
        failed_at: row.get(13)?,
        failing_cause,
    })
}

pub(crate) fn get(connection: &Connection, indexer_id: &IndexerId) -> Result<Stored, StoreError> {
    let found = connection
        .query_row(
            &format!("SELECT {COLUMNS} FROM feed WHERE indexer_id = ?1"),
            [indexer_id.as_str()],
            stored,
        )
        .optional()?;
    Ok(found.unwrap_or_else(|| Stored {
        indexer_id: indexer_id.clone(),
        row: FeedRow::default(),
        polled_at: None,
        succeeded_at: None,
        gap_opened_at: None,
        failing: None,
        failed_at: None,
        failing_cause: None,
    }))
}

/// Records that the Indexer is failing for `cause` at `now`. Returns whether it was not
/// already failing for this cause, so the caller says so once.
pub(crate) fn failed(
    connection: &Connection,
    indexer_id: &IndexerId,
    cause: FailingCause,
    reason: &str,
    now: i64,
) -> Result<bool, StoreError> {
    let before = get(connection, indexer_id)?.failing_cause;
    connection.execute(
        &format!(
            "INSERT INTO feed (indexer_id, failing, failed_at, failing_cause)
             VALUES (?, ?, {TEXT_TIME}, ?)
             ON CONFLICT (indexer_id) DO UPDATE SET failing = excluded.failing,
                 failed_at = excluded.failed_at, failing_cause = excluded.failing_cause"
        ),
        rusqlite::params![indexer_id.as_str(), reason, now, cause.as_str()],
    )?;
    Ok(before != Some(cause))
}

/// Clears whatever [`failed`] recorded, if `worked` disproves its cause. Returns whether
/// there was one to clear.
pub(crate) fn worked(
    connection: &Connection,
    indexer_id: &IndexerId,
    worked: Worked,
) -> Result<bool, StoreError> {
    let Some(cause) = get(connection, indexer_id)?.failing_cause else {
        return Ok(false);
    };
    if !worked.clears(cause) {
        return Ok(false);
    }
    connection.execute(
        "UPDATE feed SET failing = NULL, failed_at = NULL, failing_cause = NULL
         WHERE indexer_id = ?1",
        [indexer_id.as_str()],
    )?;
    Ok(true)
}

pub(crate) fn put(
    connection: &Connection,
    indexer_id: &IndexerId,
    feed: &FeedRow,
) -> Result<(), StoreError> {
    let cursor = feed.cursor.as_ref();
    // A map of words to counts always serializes.
    let dropped = (!feed.dropped.is_empty())
        .then(|| serde_json::to_string(&feed.dropped).ok())
        .flatten();
    connection.execute(
        &format!(
            "INSERT INTO feed (indexer_id, cursor, cursor_published_at, polled_at, error,
                 succeeded_at, seen, matched, gap_opened_at, dropped)
             VALUES (?, ?, ?, {TEXT_TIME}, ?, {TEXT_TIME}, ?, ?, {TEXT_TIME}, ?)
             ON CONFLICT (indexer_id) DO UPDATE SET cursor = excluded.cursor,
                 cursor_published_at = excluded.cursor_published_at,
                 polled_at = excluded.polled_at, error = excluded.error,
                 succeeded_at = excluded.succeeded_at, seen = excluded.seen,
                 matched = excluded.matched, gap_opened_at = excluded.gap_opened_at,
                 dropped = excluded.dropped"
        ),
        rusqlite::params![
            indexer_id.as_str(),
            cursor.map(|c| c.release_id.as_str()),
            cursor.and_then(|c| c.published_at.as_deref()),
            feed.polled_at,
            feed.error,
            feed.succeeded_at,
            feed.seen,
            feed.matched,
            feed.gap_opened_at,
            dropped,
        ],
    )?;
    Ok(())
}

/// Every Feed the worker has polled, by Indexer.
pub(crate) fn all(connection: &Connection) -> Result<Vec<Stored>, StoreError> {
    let mut statement =
        connection.prepare(&format!("SELECT {COLUMNS} FROM feed ORDER BY indexer_id"))?;
    let rows = statement.query_map([], stored)?;
    Ok(rows.collect::<Result<Vec<_>, rusqlite::Error>>()?)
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

/// Remembers `releases` as seen at `now`, and forgets what was seen before `forget_before`.
pub(crate) fn see(
    connection: &Connection,
    releases: &[ReleaseId],
    now: i64,
    forget_before: i64,
) -> Result<(), StoreError> {
    connection.execute(
        &format!("DELETE FROM release_seen WHERE seen_at < {TEXT_TIME}"),
        [forget_before],
    )?;
    let mut statement = connection.prepare(&format!(
        "INSERT INTO release_seen (release_id, seen_at) VALUES (?, {TEXT_TIME})
         ON CONFLICT DO NOTHING"
    ))?;
    for id in releases {
        statement.execute((id.as_str(), now))?;
    }
    Ok(())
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
            categories: Vec::new(),
            ids: ExternalIds::default(),
            info_url: None,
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
            if !read.page(page, Some(&cursor(&c))) {
                break;
            }
        }
        assert_eq!(asked, 2, "stops on the page with the Cursor");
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
        assert!(!read.page(page, Some(&cursor(&gone))));
        assert!(read.reached);
        assert_eq!(names(&read), ["new"]);
    }

    #[test]
    fn running_out_of_pages_before_the_cursor_is_not_reaching_it() {
        let c = release("c", "2026-12-11T10:00:00Z");
        let mut read = Read::default();
        assert!(read.page(
            vec![release("e", "2026-12-11T12:00:00Z")],
            Some(&cursor(&c))
        ));
        assert!(
            !read.page(Vec::new(), Some(&cursor(&c))),
            "an empty page ends it"
        );
        assert!(!read.reached);
        assert_eq!(names(&read), ["e"]);
    }
}
