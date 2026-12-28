//! What is marked for cleanup, approved and kept. Automations mark, a person or the timer
//! approves, and Keep wins over both. A mark is of a film, a whole show or one season.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use bowerbird_core::id::{PartId, TitleId};
use bowerbird_core::store::{StoreError, event_log, record};
use bowerbird_core::{Event, LoggedEvent, Title, date};
use rusqlite::{Connection, OptionalExtension};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{automation, want};

/// One `cleanup` row. All default, it is not stored.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Cleanup {
    #[serde(default, with = "date::stored_option")]
    marked_at: Option<i64>,
    #[serde(default, with = "date::stored_option")]
    approved_at: Option<i64>,
    #[serde(default)]
    keep: bool,
}

/// A Title's rows by season; `None` is the film's or the whole show's.
type Rows = BTreeMap<Option<u32>, Cleanup>;

/// What `title_read` says of one mark or Keep.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct CleanupState {
    /// Null for the film or the whole show.
    pub season: Option<u32>,
    /// RFC 3339, UTC.
    pub marked_at: Option<String>,
    pub approved_at: Option<String>,
    pub keep: bool,
}

/// A film, show or season that is marked, has files and is not kept.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct Pending {
    pub title: Title,
    /// Null for the film or the whole show.
    pub season: Option<u32>,
    /// Of its files, without a show's kept seasons.
    pub bytes: u64,
    /// RFC 3339, UTC: when its newest file came.
    pub added_at: String,
    pub marked_at: String,
    /// Null until a person or the timer approves it.
    pub approved_at: Option<String>,
    /// When the timer approves it; null once approved and while the timer is off.
    pub approves_at: Option<String>,
}

/// A live file of a Title, once per film or episode it holds.
#[derive(Debug, Clone)]
pub(crate) struct Held {
    pub(crate) part: PartId,
    pub(crate) season: Option<u32>,
    path: (String, String),
    bytes: u64,
    /// RFC 3339, UTC.
    arrived: String,
}

/// The live files of each of `title_ids`.
pub(crate) fn held(
    connection: &Connection,
    title_ids: &[&TitleId],
) -> Result<HashMap<TitleId, Vec<Held>>, StoreError> {
    let ids = serde_json::to_string(&title_ids.iter().map(|id| id.as_str()).collect::<Vec<_>>())?;
    // `arrived` as `MediaFile::arrived` reads it.
    let mut statement = connection.prepare(
        "SELECT part.title_id, json_extract(part.body, '$.season'), media_file.media_path_id,
             media_file.path, json_extract(media_file.body, '$.bytes'),
             coalesce(json_extract(media_file.body, '$.arrived_at'),
                 json_extract(media_file.body, '$.added_at')), part.id
         FROM part CROSS JOIN media_file ON media_file.part_id = part.id
         WHERE part.title_id IN (SELECT value FROM json_each(?1))
             AND json_extract(media_file.body, '$.replaced_by') IS NULL
             AND json_extract(media_file.body, '$.gone_at') IS NULL",
    )?;
    let rows = statement.query_map([ids], |row| {
        Ok((
            row.get::<_, TitleId>(0)?,
            Held {
                season: row.get(1)?,
                path: (row.get(2)?, row.get(3)?),
                bytes: u64::try_from(row.get::<_, i64>(4)?).unwrap_or(0),
                arrived: row.get(5)?,
                part: row.get(6)?,
            },
        ))
    })?;
    let mut held: HashMap<TitleId, Vec<Held>> = HashMap::new();
    for row in rows {
        let (title_id, file) = row?;
        held.entry(title_id).or_default().push(file);
    }
    Ok(held)
}

/// The bytes of `files`, one that holds several episodes once.
pub(crate) fn bytes_of<'a>(files: impl IntoIterator<Item = &'a Held>) -> u64 {
    let mut seen = BTreeSet::new();
    (files.into_iter())
        .filter(|file| seen.insert(&file.path))
        .map(|file| file.bytes)
        .sum()
}

/// When the newest of `files` came.
pub(crate) fn newest_of<'a>(files: impl IntoIterator<Item = &'a Held>) -> Option<&'a str> {
    files.into_iter().map(|file| file.arrived.as_str()).max()
}

/// Whether a mark on `season` covers `file`.
fn covers(season: Option<u32>, file: &Held) -> bool {
    season.is_none() || file.season == season
}

fn has_file(
    connection: &Connection,
    title_id: &TitleId,
    season: Option<u32>,
) -> Result<bool, StoreError> {
    let held = held(connection, &[title_id])?.remove(title_id);
    Ok(held
        .unwrap_or_default()
        .iter()
        .any(|file| covers(season, file)))
}

fn read(
    connection: &Connection,
    title_id: &TitleId,
    season: Option<u32>,
) -> Result<Cleanup, StoreError> {
    let body: Option<String> = connection
        .query_row(
            "SELECT body FROM cleanup WHERE title_id = ?1 AND season IS ?2",
            (title_id, season),
            |row| row.get(0),
        )
        .optional()?;
    body.map_or(Ok(Cleanup::default()), |body| {
        record::decode("cleanup", title_id.as_str(), &body)
    })
}

fn write(
    connection: &Connection,
    title_id: &TitleId,
    season: Option<u32>,
    cleanup: Cleanup,
) -> Result<(), StoreError> {
    connection.execute(
        "DELETE FROM cleanup WHERE title_id = ?1 AND season IS ?2",
        (title_id, season),
    )?;
    if cleanup != Cleanup::default() {
        connection.execute(
            "INSERT INTO cleanup (title_id, season, body) VALUES (?1, ?2, ?3)",
            (title_id, season, record::encode(&cleanup)?),
        )?;
    }
    Ok(())
}

fn rows_of(connection: &Connection, title_id: &TitleId) -> Result<Rows, StoreError> {
    let mut statement =
        connection.prepare("SELECT season, body FROM cleanup WHERE title_id = ?1")?;
    let rows = statement.query_map([title_id], |row| {
        Ok((row.get::<_, Option<u32>>(0)?, row.get::<_, String>(1)?))
    })?;
    let mut found = Rows::new();
    for row in rows {
        let (season, body) = row?;
        found.insert(season, record::decode("cleanup", title_id.as_str(), &body)?);
    }
    Ok(found)
}

fn all(connection: &Connection) -> Result<BTreeMap<TitleId, Rows>, StoreError> {
    let mut statement = connection.prepare("SELECT title_id, season, body FROM cleanup")?;
    let rows = statement.query_map([], |row| {
        Ok((
            row.get::<_, TitleId>(0)?,
            row.get::<_, Option<u32>>(1)?,
            row.get::<_, String>(2)?,
        ))
    })?;
    let mut found: BTreeMap<TitleId, Rows> = BTreeMap::new();
    for row in rows {
        let (title_id, season, body) = row?;
        let cleanup = record::decode("cleanup", title_id.as_str(), &body)?;
        found.entry(title_id).or_default().insert(season, cleanup);
    }
    Ok(found)
}

/// Whether `season`, or the whole show it is of, is kept.
fn is_kept(rows: &Rows, season: Option<u32>) -> bool {
    [None, season]
        .iter()
        .any(|at| rows.get(at).is_some_and(|row| row.keep))
}

/// The Title's marks and Keeps, the whole one first.
pub fn of_title(
    connection: &Connection,
    title_id: &TitleId,
) -> Result<Vec<CleanupState>, StoreError> {
    let rows = rows_of(connection, title_id)?;
    Ok((rows.into_iter())
        .map(|(season, row)| CleanupState {
            season,
            marked_at: row.marked_at.map(date::timestamp),
            approved_at: row.approved_at.map(date::timestamp),
            keep: row.keep,
        })
        .collect())
}

/// Whether [`mark`] would change something.
pub(crate) fn can_mark(
    connection: &Connection,
    title_id: &TitleId,
    season: Option<u32>,
) -> Result<bool, StoreError> {
    Ok(read(connection, title_id, season)?.marked_at.is_none()
        && has_file(connection, title_id, season)?)
}

/// Marks the film, show or season for `automation`, by its name. Nothing where it is marked
/// already or has no file. Runs in the caller's transaction, which publishes the Event.
pub(crate) fn mark(
    connection: &Connection,
    title_id: &TitleId,
    season: Option<u32>,
    automation: &str,
    now: i64,
) -> Result<Option<LoggedEvent>, StoreError> {
    if !can_mark(connection, title_id, season)? {
        return Ok(None);
    }
    let marked = Cleanup {
        marked_at: Some(now),
        ..read(connection, title_id, season)?
    };
    write(connection, title_id, season, marked)?;
    let (by, title) = (
        automation::BY.to_owned(),
        want::title(connection, title_id)?,
    );
    let automation = automation.to_owned();
    let event = match season {
        None => Event::TitleCleanupMarked {
            by,
            title,
            automation,
        },
        Some(season) => Event::SeasonCleanupMarked {
            by,
            title,
            season,
            automation,
        },
    };
    Ok(Some(event_log::append(connection, &event)?))
}

/// A person's approval of a mark; nothing where it is approved already. Runs in the caller's
/// transaction, which publishes the Event.
pub fn approve(
    connection: &Connection,
    title_id: &TitleId,
    season: Option<u32>,
    now: i64,
    by: &str,
) -> Result<Option<LoggedEvent>, StoreError> {
    let title = want::title(connection, title_id)?;
    let rows = rows_of(connection, title_id)?;
    let named = named(&title, season);
    let row = rows.get(&season).copied().unwrap_or_default();
    if row.marked_at.is_none() {
        return Err(StoreError::Conflict(format!(
            "{named} is not marked for cleanup"
        )));
    }
    if is_kept(&rows, season) {
        return Err(StoreError::Conflict(format!("{named} is kept")));
    }
    if row.approved_at.is_some() {
        return Ok(None);
    }
    approve_row(connection, title, season, row, now, Some(by)).map(Some)
}

/// The timer: approves each mark at least `after` seconds old that is not kept. Runs in the
/// caller's transaction, which publishes the Events.
pub fn approve_older(
    connection: &Connection,
    now: i64,
    after: i64,
) -> Result<Vec<LoggedEvent>, StoreError> {
    let mut logged = Vec::new();
    for (title_id, rows) in all(connection)? {
        for (season, row) in &rows {
            let due = (row.marked_at).is_some_and(|at| now.saturating_sub(at) >= after);
            if due && row.approved_at.is_none() && !is_kept(&rows, *season) {
                let title = want::title(connection, &title_id)?;
                logged.push(approve_row(connection, title, *season, *row, now, None)?);
            }
        }
    }
    Ok(logged)
}

fn approve_row(
    connection: &Connection,
    title: Title,
    season: Option<u32>,
    row: Cleanup,
    now: i64,
    by: Option<&str>,
) -> Result<LoggedEvent, StoreError> {
    let approved = Cleanup {
        approved_at: Some(now),
        ..row
    };
    write(connection, &title.id, season, approved)?;
    let by = by.map(str::to_owned);
    let event = match season {
        None => Event::TitleCleanupApproved { by, title },
        Some(season) => Event::SeasonCleanupApproved { by, title, season },
    };
    event_log::append(connection, &event)
}

/// Keeps the film, show or season, or keeps it no more. Off, each mark it held back starts over:
/// marked now and not approved, its own, a season's show's, and those of a show's seasons.
/// Nothing where it stands so already. Runs in the caller's transaction, which publishes the
/// Event.
pub fn set_keep(
    connection: &Connection,
    title_id: &TitleId,
    season: Option<u32>,
    keep: bool,
    now: i64,
    by: &str,
) -> Result<Option<LoggedEvent>, StoreError> {
    let title = want::title(connection, title_id)?;
    if let Some(season) = season {
        if !title.kind.is_show() {
            return Err(StoreError::Conflict(format!("{} is a film", title.name)));
        }
        if !(want::parts(connection, title_id)?.iter()).any(|part| part.season == Some(season)) {
            let message = format!("{} has no season {season}", title.name);
            return Err(StoreError::Conflict(message));
        }
    }
    let row = read(connection, title_id, season)?;
    if row.keep == keep {
        return Ok(None);
    }
    write(connection, title_id, season, Cleanup { keep, ..row })?;
    if !keep {
        for (at, row) in rows_of(connection, title_id)? {
            let held_back = season.is_none() || at.is_none() || at == season;
            if held_back && row.marked_at.is_some() {
                let again = Cleanup {
                    marked_at: Some(now),
                    approved_at: None,
                    ..row
                };
                write(connection, title_id, at, again)?;
            }
        }
    }
    let by = by.to_owned();
    let event = match (season, keep) {
        (None, true) => Event::TitleKept { by, title },
        (None, false) => Event::TitleKeepRemoved { by, title },
        (Some(season), true) => Event::SeasonKept { by, title, season },
        (Some(season), false) => Event::SeasonKeepRemoved { by, title, season },
    };
    Ok(Some(event_log::append(connection, &event)?))
}

/// Ends the marks and approvals of what has no file any more; Keep stays. For the transaction in
/// which a file goes, once what replaces it is recorded.
pub fn settle(connection: &Connection, title_id: &TitleId) -> Result<(), StoreError> {
    let rows = rows_of(connection, title_id)?;
    if rows.values().all(|row| row.marked_at.is_none()) {
        return Ok(());
    }
    let held = held(connection, &[title_id])?.remove(title_id);
    let held = held.unwrap_or_default();
    let ended = (rows.keys()).filter(|season| !held.iter().any(|file| covers(**season, file)));
    unmark(connection, title_id, ended.copied())
}

/// Ends the marks and approvals of `seasons`, `None` the film's or whole show's; Keep stays.
fn unmark(
    connection: &Connection,
    title_id: &TitleId,
    seasons: impl IntoIterator<Item = Option<u32>>,
) -> Result<(), StoreError> {
    for season in seasons {
        let keep = read(connection, title_id, season)?.keep;
        let kept = Cleanup {
            keep,
            ..Cleanup::default()
        };
        write(connection, title_id, season, kept)?;
    }
    Ok(())
}

/// Ends all of the Title's marks and approvals, for a new match; Keep stays.
pub(crate) fn unmark_all(connection: &Connection, title_id: &TitleId) -> Result<(), StoreError> {
    let seasons: Vec<_> = rows_of(connection, title_id)?.into_keys().collect();
    unmark(connection, title_id, seasons)
}

/// `other` joins `title_id`: Keep stays from either, and the marks and approvals of both go.
pub(crate) fn join(
    connection: &Connection,
    title_id: &TitleId,
    other: &TitleId,
) -> Result<(), StoreError> {
    unmark_all(connection, title_id)?;
    for (season, row) in rows_of(connection, other)? {
        if row.keep {
            let kept = Cleanup {
                keep: true,
                ..Cleanup::default()
            };
            write(connection, title_id, season, kept)?;
        }
    }
    unmark_all(connection, other)
}

/// Forgets the Title's rows, Keep too: it was removed.
pub(crate) fn forget(connection: &Connection, title_id: &TitleId) -> Result<(), StoreError> {
    connection.execute("DELETE FROM cleanup WHERE title_id = ?1", [title_id])?;
    Ok(())
}

/// The season of each live file row, for [`moved`].
pub(crate) fn seasons_of_files(
    connection: &Connection,
    title_id: &TitleId,
) -> Result<HashMap<String, Option<u32>>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT media_file.id, json_extract(part.body, '$.season')
         FROM part CROSS JOIN media_file ON media_file.part_id = part.id
         WHERE part.title_id = ?1 AND json_extract(media_file.body, '$.replaced_by') IS NULL
             AND json_extract(media_file.body, '$.gone_at') IS NULL",
    )?;
    let rows = statement.query_map([title_id], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// After a refresh: a mark on a season that lost or gained a held episode was set on other files,
/// so it ends. `before` is what [`seasons_of_files`] said.
pub(crate) fn moved(
    connection: &Connection,
    title_id: &TitleId,
    before: &HashMap<String, Option<u32>>,
) -> Result<(), StoreError> {
    let mut seasons = BTreeSet::new();
    for (file, now) in seasons_of_files(connection, title_id)? {
        if let Some(was) = before.get(&file).filter(|was| **was != now) {
            seasons.extend([*was, now]);
        }
    }
    // The whole show's mark is on the same files as before.
    seasons.remove(&None);
    unmark(connection, title_id, seasons)?;
    settle(connection, title_id)
}

/// What is marked, has files and is not kept, the one added first on top. `after`: the timer's
/// wait in seconds, `None` while it is off.
pub fn pending(connection: &Connection, after: Option<i64>) -> Result<Vec<Pending>, StoreError> {
    let all = all(connection)?;
    let marked: Vec<&TitleId> = (all.iter())
        .filter(|(_, rows)| rows.values().any(|row| row.marked_at.is_some()))
        .map(|(id, _)| id)
        .collect();
    let mut held = held(connection, &marked)?;
    let mut pending = Vec::new();
    for title_id in marked {
        let (rows, held) = (&all[title_id], held.remove(title_id).unwrap_or_default());
        for (&season, row) in rows {
            let Some(marked_at) = row.marked_at.filter(|_| !is_kept(rows, season)) else {
                continue;
            };
            let files: Vec<&Held> = (held.iter())
                .filter(|file| covers(season, file) && !is_kept(rows, file.season))
                .collect();
            let Some(added_at) = newest_of(files.iter().copied()) else {
                continue;
            };
            pending.push(Pending {
                title: want::title(connection, title_id)?,
                season,
                bytes: bytes_of(files.iter().copied()),
                added_at: added_at.to_owned(),
                marked_at: date::timestamp(marked_at),
                approved_at: row.approved_at.map(date::timestamp),
                approves_at: (after.filter(|_| row.approved_at.is_none()))
                    .map(|after| date::timestamp(marked_at.saturating_add(after))),
            });
        }
    }
    pending.sort_by(|a, b| {
        (&a.added_at, &a.title.id, a.season).cmp(&(&b.added_at, &b.title.id, b.season))
    });
    Ok(pending)
}

fn named(title: &Title, season: Option<u32>) -> String {
    match season {
        None => title.name.clone(),
        Some(season) => format!("{} season {season}", title.name),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use bowerbird_core::EventBus;
    use bowerbird_core::id::{MediaFileId, ProfileId};
    use bowerbird_core::plugin::{PartMetadata, ReleaseDates, ShowStatus, TitleMetadata};
    use bowerbird_core::{ExternalIds, Kind, Scope};

    use super::*;
    use crate::want::{NewWant, Picked};

    pub(crate) const DAY: i64 = 86_400;
    /// 2026-01-01.
    pub(crate) const NOW: i64 = 1_767_225_600;
    pub(crate) const GB: u64 = 1_000_000_000;

    pub(crate) fn with(test: impl FnOnce(&mut Connection)) {
        let dir = tempfile::tempdir().unwrap();
        crate::testing::store(dir.path())
            .call_at_start(|c| {
                test(c);
                Ok(())
            })
            .unwrap();
    }

    fn part(season: Option<u32>, number: Option<u32>, out: &str) -> PartMetadata {
        PartMetadata {
            absolute: None,
            running_minutes: None,
            season,
            number,
            name: None,
            release_dates: ReleaseDates {
                digital: Some(out.to_owned()),
                ..ReleaseDates::default()
            },
            tvdb_id: None,
        }
    }

    pub(crate) fn metadata(
        kind: Kind,
        name: &str,
        id: u64,
        parts: Vec<PartMetadata>,
    ) -> TitleMetadata {
        TitleMetadata {
            ids: ExternalIds {
                tmdb_id: Some(id),
                ..ExternalIds::default()
            },
            status: Some(ShowStatus::Continuing),
            parts,
            ..TitleMetadata::new(kind, name, Some(2020))
        }
    }

    /// Matched, its `scope` wanted and nothing held.
    pub(crate) fn add(c: &mut Connection, metadata: &TitleMetadata, scope: Scope) -> TitleId {
        let input = NewWant {
            kind: metadata.kind,
            name: metadata.name.clone(),
            year: metadata.year,
            ids: metadata.ids.clone(),
            scope,
            profile_id: ProfileId::new("any"),
        };
        let bus = EventBus::default();
        let (places, adopts) = (want::all_placeable(), want::adopts_nothing());
        let picked = Picked::default();
        let want = want::add_picked(c, &bus, input, &picked, &places, &adopts, "a").unwrap();
        want::match_title(
            c,
            &bus,
            &want.id,
            metadata,
            None,
            "2026-01-01",
            NOW,
            &adopts,
            None,
        )
        .unwrap();
        want.title.id
    }

    pub(crate) fn film(c: &mut Connection) -> TitleId {
        let parts = vec![part(None, None, "2020-01-01")];
        add(c, &metadata(Kind::Film, "Salt", 1, parts), Scope::default())
    }

    /// Seasons 1 and 2 of two episodes each are out; season 3 has one out and one to come.
    pub(crate) fn seasons() -> TitleMetadata {
        let out = [(1, 1), (1, 2), (2, 1), (2, 2), (3, 1)];
        let mut parts: Vec<_> = (out.iter())
            .map(|(season, number)| part(Some(*season), Some(*number), "2020-01-01"))
            .collect();
        parts.push(part(Some(3), Some(2), "2999-01-01"));
        metadata(Kind::Show, "Marrow", 2, parts)
    }

    pub(crate) fn show(c: &mut Connection) -> TitleId {
        add(c, &seasons(), Scope::seasons([3].into(), false))
    }

    /// Holds the file `path` for the episode, or for the film with no season; came at `arrived`.
    pub(crate) fn hold(
        c: &Connection,
        title: &TitleId,
        episode: Option<(u32, u32)>,
        path: &str,
        bytes: u64,
        arrived: i64,
    ) {
        let part = (want::parts(c, title).unwrap().into_iter())
            .find(|part| part.season.zip(part.number) == episode)
            .unwrap();
        c.execute(
            "INSERT INTO media_file (id, part_id, media_path_id, path, body) VALUES (?1, ?2, 'media',
                 ?3, json_object('bytes', ?4, 'added_at', ?5))",
            (
                MediaFileId::generate(),
                part.id,
                path,
                i64::try_from(bytes).unwrap(),
                date::timestamp(arrived),
            ),
        )
        .unwrap();
    }

    /// The Marrow above with a file of 1 GB for each episode of seasons 1 and 2.
    pub(crate) fn held_show(c: &mut Connection) -> TitleId {
        let title = show(c);
        for (season, number) in [(1, 1), (1, 2), (2, 1), (2, 2)] {
            let path = format!("{season}{number}.mkv");
            hold(c, &title, Some((season, number)), &path, GB, NOW - 9 * DAY);
        }
        title
    }

    fn gone(c: &Connection, path_like: &str) {
        c.execute(
            "UPDATE media_file SET body = json_set(body, '$.gone_at', '2026-01-01T00:00:00Z')
             WHERE path LIKE ?1",
            [path_like],
        )
        .unwrap();
    }

    pub(crate) fn marked(c: &Connection, title: &TitleId, season: Option<u32>, at: i64) -> bool {
        mark(c, title, season, "Old", at).unwrap().is_some()
    }

    fn keeps(c: &Connection, title: &TitleId, season: Option<u32>, keep: bool) -> bool {
        set_keep(c, title, season, keep, NOW, "a")
            .unwrap()
            .is_some()
    }

    /// Each row as (season, marked day before now, approved, kept).
    fn stands(c: &Connection, title: &TitleId) -> Vec<(Option<u32>, Option<i64>, bool, bool)> {
        (rows_of(c, title).unwrap().into_iter())
            .map(|(season, row)| {
                let marked = row.marked_at.map(|at| (NOW - at) / DAY);
                (season, marked, row.approved_at.is_some(), row.keep)
            })
            .collect()
    }

    fn waiting(c: &Connection) -> Vec<Option<u32>> {
        let pending = pending(c, None).unwrap();
        pending.into_iter().map(|one| one.season).collect()
    }

    fn names(c: &Connection) -> Vec<String> {
        crate::testing::ids(
            c,
            "SELECT name FROM event WHERE name LIKE '%cleanup%' OR name LIKE '%ke%p%' ORDER BY seq",
        )
    }

    #[test]
    fn a_mark_needs_a_file_and_the_first_one_stays() {
        with(|c| {
            let title = film(c);
            assert!(!marked(c, &title, None, NOW), "nothing is held");
            hold(c, &title, None, "a.mkv", GB, NOW);
            assert!(marked(c, &title, None, NOW - 3 * DAY));
            assert!(!marked(c, &title, None, NOW), "marked already");
            assert_eq!(stands(c, &title), [(None, Some(3), false, false)]);
            gone(c, "a.mkv");
            settle(c, &title).unwrap();
            assert!(!marked(c, &title, None, NOW), "its file is gone");
            assert_eq!(names(c), ["title.cleanup_marked"]);
        });
    }

    #[test]
    fn a_season_is_marked_by_its_own_files_and_beside_its_show() {
        with(|c| {
            let title = held_show(c);
            assert!(!marked(c, &title, Some(3), NOW), "season 3 has no file");
            assert!(marked(c, &title, Some(1), NOW - 2 * DAY));
            assert!(marked(c, &title, None, NOW - DAY));
            approve(c, &title, Some(1), NOW, "a").unwrap();
            assert_eq!(
                stands(c, &title),
                [
                    (None, Some(1), false, false),
                    (Some(1), Some(2), true, false)
                ]
            );
            assert_eq!(waiting(c), [None, Some(1)]);
            assert_eq!(
                names(c),
                [
                    "season.cleanup_marked",
                    "title.cleanup_marked",
                    "season.cleanup_approved"
                ]
            );
        });
    }

    #[test]
    fn only_what_is_marked_and_not_kept_is_approved() {
        with(|c| {
            let title = held_show(c);
            let refused = |c: &Connection, season| match approve(c, &title, season, NOW, "a") {
                Err(StoreError::Conflict(why)) => why,
                other => panic!("{other:?}"),
            };
            assert_eq!(refused(c, None), "Marrow is not marked for cleanup");
            assert_eq!(
                refused(c, Some(1)),
                "Marrow season 1 is not marked for cleanup"
            );
            marked(c, &title, Some(1), NOW);
            marked(c, &title, Some(2), NOW);
            keeps(c, &title, Some(1), true);
            assert_eq!(refused(c, Some(1)), "Marrow season 1 is kept");
            assert!(approve(c, &title, Some(2), NOW, "a").unwrap().is_some());
            assert!(
                approve(c, &title, Some(2), NOW, "a").unwrap().is_none(),
                "twice"
            );
            keeps(c, &title, None, true);
            assert_eq!(refused(c, Some(2)), "Marrow season 2 is kept");
        });
    }

    #[test]
    fn the_timer_approves_at_its_day_and_never_what_is_kept() {
        with(|c| {
            let (film, title) = (film(c), held_show(c));
            hold(c, &film, None, "a.mkv", GB, NOW);
            marked(c, &film, None, NOW - 14 * DAY);
            marked(c, &title, Some(1), NOW - 14 * DAY + 1);
            marked(c, &title, Some(2), NOW - 20 * DAY);
            keeps(c, &title, Some(2), true);
            let approved = |c: &Connection, now| approve_older(c, now, 14 * DAY).unwrap();
            let first = approved(c, NOW);
            assert!(
                matches!(&first[..], [logged] if matches!(&logged.event,
                    Event::TitleCleanupApproved { by: None, title } if title.id == film)),
                "{first:?}"
            );
            assert_eq!(approved(c, NOW).len(), 0, "once");
            assert_eq!(approved(c, NOW + 1).len(), 1);
            keeps(c, &title, None, true);
            assert_eq!(approved(c, NOW + 90 * DAY).len(), 0);
        });
    }

    #[test]
    fn a_show_kept_before_the_mark_keeps_a_season_marked_later() {
        with(|c| {
            let title = held_show(c);
            assert!(keeps(c, &title, None, true));
            assert!(marked(c, &title, Some(1), NOW - 30 * DAY));
            assert_eq!(waiting(c), []);
            assert_eq!(approve_older(c, NOW, DAY).unwrap().len(), 0);
        });
    }

    /// The marks Keep held back start over, and only those.
    #[test]
    fn keep_taken_off_starts_the_marks_it_held_over() {
        let (old, new) = ((Some(5), true), (Some(0), false));
        for (season, [show, one, two]) in [
            (None, [new, new, new]),
            (Some(1), [new, new, old]),
            (Some(2), [new, old, new]),
        ] {
            with(|c| {
                let title = held_show(c);
                for at in [None, Some(1), Some(2)] {
                    marked(c, &title, at, NOW - 5 * DAY);
                    approve(c, &title, at, NOW, "a").unwrap();
                }
                assert!(keeps(c, &title, season, true));
                assert!(!keeps(c, &title, season, true), "kept already");
                assert!(keeps(c, &title, season, false));
                assert!(!keeps(c, &title, season, false), "not kept already");
                let after = [(None, show), (Some(1), one), (Some(2), two)];
                let after = after.map(|(at, (day, approved))| (at, day, approved, false));
                assert_eq!(stands(c, &title), after, "{season:?}");
            });
        }
    }

    #[test]
    fn keep_needs_no_mark_and_a_season_that_is() {
        with(|c| {
            let (film, title) = (film(c), show(c));
            assert!(keeps(c, &film, None, true));
            assert!(keeps(c, &title, Some(3), true));
            assert!(keeps(c, &title, Some(3), false));
            assert_eq!(stands(c, &title), [], "an empty row is not stored");
            let refused = |title, season| match set_keep(c, title, season, true, NOW, "a") {
                Err(StoreError::Conflict(why)) => why,
                other => panic!("{other:?}"),
            };
            assert_eq!(refused(&film, Some(1)), "Salt is a film");
            assert_eq!(refused(&title, Some(9)), "Marrow has no season 9");
            assert_eq!(
                names(c),
                ["title.kept", "season.kept", "season.keep_removed"]
            );
        });
    }

    #[test]
    fn a_mark_ends_with_its_last_file_and_keep_stays() {
        with(|c| {
            let title = held_show(c);
            for at in [None, Some(1), Some(2)] {
                marked(c, &title, at, NOW);
                approve(c, &title, at, NOW, "a").unwrap();
            }
            keeps(c, &title, Some(1), true);
            gone(c, "11.mkv");
            settle(c, &title).unwrap();
            assert_eq!(stands(c, &title).len(), 3, "season 1 has a file yet");
            gone(c, "1%.mkv");
            settle(c, &title).unwrap();
            assert_eq!(
                stands(c, &title),
                [
                    (None, Some(0), true, false),
                    (Some(1), None, false, true),
                    (Some(2), Some(0), true, false)
                ]
            );
            gone(c, "%");
            settle(c, &title).unwrap();
            assert_eq!(stands(c, &title), [(Some(1), None, false, true)]);
        });
    }

    #[test]
    fn a_better_copy_keeps_the_mark() {
        with(|c| {
            let title = film(c);
            hold(c, &title, None, "a.mkv", GB, NOW - DAY);
            marked(c, &title, None, NOW);
            c.execute(
                "UPDATE media_file SET body = json_set(body, '$.replaced_by', 'x')",
                [],
            )
            .unwrap();
            hold(c, &title, None, "b.mkv", 2 * GB, NOW);
            settle(c, &title).unwrap();
            assert_eq!(stands(c, &title), [(None, Some(0), false, false)]);
        });
    }

    #[test]
    fn a_row_counts_what_its_approval_covers() {
        with(|c| {
            let (film, title) = (film(c), held_show(c));
            hold(c, &film, None, "a.mkv", 3 * GB, NOW - 40 * DAY);
            // One file that holds an episode of each season.
            hold(c, &title, Some((1, 1)), "both.mkv", GB, NOW - DAY);
            hold(c, &title, Some((2, 1)), "both.mkv", GB, NOW - DAY);
            for (id, season) in [
                (&title, None),
                (&title, Some(1)),
                (&title, Some(2)),
                (&film, None),
            ] {
                marked(c, id, season, NOW - 4 * DAY);
            }
            let rows = |c: &Connection| -> Vec<_> {
                let pending = pending(c, Some(14 * DAY)).unwrap();
                (pending.into_iter())
                    .map(|one| (one.title.name, one.season, one.bytes / GB))
                    .collect()
            };
            let row = |name: &str, season, gb| (name.to_owned(), season, gb);
            assert_eq!(
                rows(c),
                [
                    row("Salt", None, 3),
                    row("Marrow", None, 5),
                    row("Marrow", Some(1), 3),
                    row("Marrow", Some(2), 3)
                ]
            );
            keeps(c, &title, Some(1), true);
            assert_eq!(
                rows(c),
                [
                    row("Salt", None, 3),
                    row("Marrow", None, 3),
                    row("Marrow", Some(2), 3)
                ]
            );
            keeps(c, &title, Some(2), true);
            assert_eq!(
                rows(c),
                [row("Salt", None, 3)],
                "nothing of the show is left"
            );
            approve(c, &film, None, NOW, "a").unwrap();
            let approves = |after| pending(c, after).unwrap()[0].approves_at.clone();
            assert_eq!(approves(Some(14 * DAY)), None, "approved");
        });
    }

    #[test]
    fn a_row_says_when_the_timer_approves_it() {
        with(|c| {
            let title = film(c);
            hold(c, &title, None, "a.mkv", GB, NOW);
            marked(c, &title, None, NOW);
            let approves = |after| pending(c, after).unwrap()[0].approves_at.clone();
            assert_eq!(approves(Some(DAY)).as_deref(), Some("2026-01-02T00:00:00Z"));
            assert_eq!(approves(None), None, "the timer is off");
        });
    }

    #[test]
    fn an_episode_moved_to_another_season_ends_both_marks() {
        with(|c| {
            let title = held_show(c);
            for at in [None, Some(1), Some(2)] {
                marked(c, &title, at, NOW);
            }
            keeps(c, &title, Some(2), true);
            let before = seasons_of_files(c, &title).unwrap();
            moved(c, &title, &before).unwrap();
            assert_eq!(stands(c, &title).len(), 3, "nothing moved");
            c.execute(
                "UPDATE part SET body = json_set(body, '$.season', 2, '$.number', 3)
                 WHERE json_extract(body, '$.season') = 1 AND json_extract(body, '$.number') = 2",
                [],
            )
            .unwrap();
            moved(c, &title, &before).unwrap();
            assert_eq!(
                stands(c, &title),
                [(None, Some(0), false, false), (Some(2), None, false, true)]
            );
        });
    }

    #[test]
    fn two_titles_joined_keep_what_either_kept_and_no_mark() {
        with(|c| {
            let (one, other) = (held_show(c), film(c));
            hold(c, &other, None, "a.mkv", GB, NOW);
            marked(c, &one, None, NOW);
            keeps(c, &one, Some(1), true);
            marked(c, &other, None, NOW);
            keeps(c, &other, None, true);
            join(c, &one, &other).unwrap();
            assert_eq!(
                stands(c, &one),
                [(None, None, false, true), (Some(1), None, false, true)]
            );
        });
    }

    #[test]
    fn a_removed_title_is_kept_no_more() {
        with(|c| {
            let title = film(c);
            hold(c, &title, None, "a.mkv", GB, NOW);
            marked(c, &title, None, NOW);
            keeps(c, &title, None, true);
            want::remove_title(c, &title, "a").unwrap();
            assert_eq!(stands(c, &title), []);
        });
    }

    #[test]
    fn another_match_ends_the_mark_and_not_keep() {
        with(|c| {
            let title = held_show(c);
            marked(c, &title, None, NOW);
            marked(c, &title, Some(1), NOW);
            keeps(c, &title, Some(1), true);
            let mut other = seasons();
            other.ids.tmdb_id = Some(3);
            want::rematch(c, &title, &other, "2026-01-01", None).unwrap();
            assert_eq!(stands(c, &title), [(Some(1), None, false, true)]);
        });
    }
}
