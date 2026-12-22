//! What each Tracker last answered for a Title, kept while the Title is: one row per film,
//! season or episode asked for, written by every search. Under 12 hours old it may be acted on
//! and spares a search; older, it only estimates and shows, its download links dropped.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use bowerbird_core::id::{IndexerId, PartId, ReleaseId, TitleId};
use bowerbird_core::store::StoreError;
use bowerbird_core::{Access, DownloadLink, ExternalIds, Part, Release, Title};
use bowerbird_wants::want;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use crate::pick::same_title;

/// How long a search's answer may be acted on, and stands instead of another search.
pub(crate) const FRESH_FOR: i64 = 12 * 3600;

/// A row's `body`.
#[derive(Serialize, Deserialize)]
struct Answer {
    part_ids: Vec<PartId>,
    /// The Title's when asked: a change of match makes the row another Title's.
    ids: ExternalIds,
    /// The Trackers that answered.
    answered: BTreeSet<IndexerId>,
    /// Without their links.
    releases: Vec<Release>,
}

/// A row, read.
#[derive(Debug, Clone)]
pub(crate) struct LastSearch {
    asked_for: String,
    /// Unix seconds.
    pub at: i64,
    pub part_ids: Vec<PartId>,
    pub answered: BTreeSet<IndexerId>,
    /// With their links only when [`LastSearch::fresh`].
    pub releases: Vec<Release>,
    linked: bool,
}

impl LastSearch {
    /// Under 12 hours old, its links kept: it may be acted on.
    pub(crate) fn fresh(&self, now: i64) -> bool {
        self.linked && now - self.at < FRESH_FOR
    }
}

/// One search: whom it asked for what, and what they answered.
pub(crate) struct Search<'a> {
    pub title: &'a Title,
    pub parts: &'a [Part],
    pub answered: BTreeSet<IndexerId>,
    pub releases: Vec<Release>,
    /// Unix seconds.
    pub at: i64,
}

fn season_key(season: u32) -> String {
    format!("s{season}")
}

/// The row a search for `parts` is kept in: several Parts are one season.
fn asked_for(parts: &[Part]) -> Option<String> {
    match parts {
        [] => None,
        [part] => Some(part.id.to_string()),
        [part, ..] => Some(part.season.map_or_else(|| part.id.to_string(), season_key)),
    }
}

/// Keeps what a search found; nothing when no Tracker answered, or for a Title not stored. A
/// season's row replaces its episodes' own, all older. What a Tracker answered under 12 hours ago
/// and did not now, not asked or failed, stays, and dates the row.
pub(crate) fn keep(connection: &mut Connection, search: Search<'_>) -> Result<(), StoreError> {
    let Some(key) = asked_for(search.parts).filter(|_| !search.answered.is_empty()) else {
        return Ok(());
    };
    let title_id = &search.title.id;
    let transaction = connection.transaction()?;
    let stored: bool = transaction.query_row(
        "SELECT EXISTS (SELECT 1 FROM title WHERE id = ?1)",
        [title_id],
        |row| row.get(0),
    )?;
    if !stored {
        return Ok(());
    }
    let (mut at, mut answered, mut releases) = (search.at, search.answered, search.releases);
    let known = (of_title(&transaction, title_id)?.into_iter())
        .find(|row| row.asked_for == key && row.fresh(search.at));
    if let Some(known) = known.filter(|known| !known.answered.is_subset(&answered)) {
        let found: HashSet<ReleaseId> = releases.iter().map(|release| release.id.clone()).collect();
        let kept = (known.releases.into_iter()).filter(|release| {
            !answered.contains(&release.indexer_id) && !found.contains(&release.id)
        });
        releases.extend(kept);
        answered.extend(known.answered);
        at = known.at;
    }
    let links: BTreeMap<ReleaseId, DownloadLink> = (releases.iter())
        .map(|release| (release.id.clone(), release.link.clone()))
        .collect();
    for release in &mut releases {
        release.link = no_link();
    }
    let answer = Answer {
        part_ids: search.parts.iter().map(|part| part.id.clone()).collect(),
        ids: search.title.ids.clone(),
        answered,
        releases,
    };
    transaction.execute(
        "INSERT OR REPLACE INTO last_search_result (title_id, asked_for, searched_at, body, links)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        (
            title_id,
            &key,
            at,
            serde_json::to_string(&answer)?,
            serde_json::to_string(&links)?,
        ),
    )?;
    if let [first, _, ..] = search.parts
        && let Some(season) = first.season
    {
        for part in want::parts(&transaction, title_id)? {
            if part.season == Some(season) {
                transaction.execute(
                    "DELETE FROM last_search_result WHERE title_id = ?1 AND asked_for = ?2",
                    (title_id, &part.id),
                )?;
            }
        }
    }
    transaction.commit()?;
    Ok(())
}

/// Drops the links of rows past 12 hours.
pub(crate) fn drop_old_links(connection: &Connection, now: i64) -> Result<(), StoreError> {
    connection.execute(
        "UPDATE last_search_result SET links = NULL
         WHERE links IS NOT NULL AND searched_at <= ?1",
        [now - FRESH_FOR],
    )?;
    Ok(())
}

/// Drops the rows of Titles that are gone.
pub(crate) fn forget_gone(connection: &Connection) -> Result<(), StoreError> {
    connection.execute(
        "DELETE FROM last_search_result WHERE title_id NOT IN (SELECT id FROM title)",
        [],
    )?;
    connection.execute(
        "DELETE FROM release_file_list WHERE title_id NOT IN (SELECT id FROM title)",
        [],
    )?;
    Ok(())
}

fn no_link() -> DownloadLink {
    DownloadLink::marked("", &Access::default())
}

/// The Title's rows, newest first. One another build wrote that does not read, or of the
/// Title's match before, is no search.
pub(crate) fn of_title(
    connection: &Connection,
    title_id: &TitleId,
) -> Result<Vec<LastSearch>, StoreError> {
    let ids = want::title(connection, title_id)?.ids;
    let mut statement = connection.prepare(
        "SELECT asked_for, searched_at, body, links FROM last_search_result
         WHERE title_id = ?1 ORDER BY searched_at DESC, asked_for",
    )?;
    let rows = statement.query_map([title_id], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, i64>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, Option<String>>(3)?,
        ))
    })?;
    let mut searches = Vec::new();
    for row in rows {
        let (asked_for, at, body, links) = row?;
        let Ok(answer) = serde_json::from_str::<Answer>(&body) else {
            continue;
        };
        if answer.ids != ids && !same_title(&answer.ids, &ids) {
            continue;
        }
        let mut links = links.and_then(|links| {
            serde_json::from_str::<BTreeMap<ReleaseId, DownloadLink>>(&links).ok()
        });
        let mut releases = answer.releases;
        if let Some(links) = &mut links {
            releases.retain_mut(|release| {
                (links.remove(&release.id)).is_some_and(|link| {
                    release.link = link;
                    true
                })
            });
        }
        searches.push(LastSearch {
            asked_for,
            at,
            part_ids: answer.part_ids,
            answered: answer.answered,
            releases,
            linked: links.is_some(),
        });
    }
    Ok(searches)
}

/// The row under 12 hours old for `group`, as `pacing::search_groups` groups Parts: its own,
/// or for one episode its whole season's when that holds every one of `used`'s answers.
pub(crate) fn fresh_for<'a>(
    rows: &'a [LastSearch],
    group: &[Part],
    used: &BTreeSet<IndexerId>,
    now: i64,
) -> Option<&'a LastSearch> {
    let find = |key: &str| (rows.iter()).find(|row| row.asked_for == key && row.fresh(now));
    let own = find(&asked_for(group)?);
    let whole = |row: &&LastSearch| used.is_subset(&row.answered);
    let season = || find(&season_key(group.first()?.season?)).filter(whole);
    own.filter(whole).or_else(season).or(own)
}
