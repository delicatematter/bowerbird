//! What is marked for cleanup, approved and kept. An automation marks, a person or the timer
//! approves, and Keep ends both. A mark is of a film, a whole show or one season, and takes it off
//! what is wanted; Keep wants it again.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use bowerbird_core::id::{MediaPathId, PartId, TitleId};
use bowerbird_core::plugin::ShowStatus;
use bowerbird_core::store::{StoreError, event_log, record};
use bowerbird_core::want::{Announced, SeasonChange};
use bowerbird_core::{Event, LibraryPath, LoggedEvent, Scope, Title, date, text_enum};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::automation::By;
use crate::want;
use crate::want::UnplaceableOf;

/// One `cleanup` row. All default, it is not stored.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Cleanup {
    #[serde(with = "date::stored_option")]
    marked_at: Option<i64>,
    #[serde(with = "date::stored_option")]
    approved_at: Option<i64>,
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
    #[schemars(with = "Option<bowerbird_core::Timestamp>")]
    pub marked_at: Option<String>,
    /// Null until a person or the timer approves it.
    #[schemars(with = "Option<bowerbird_core::Timestamp>")]
    pub approved_at: Option<String>,
    /// When the timer approves it; null once approved and while the timer is off.
    #[schemars(with = "Option<bowerbird_core::Timestamp>")]
    pub approves_at: Option<String>,
    /// No automation marks it any more.
    pub keep: bool,
}

/// A film, show or season that is marked and has files, or a season kept under a marked show.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct Pending {
    pub title: Title,
    /// Null for the film or the whole show.
    pub season: Option<u32>,
    /// Of its files, without those of a show's seasons that have a row of their own.
    pub bytes: u64,
    /// What approving a whole show covers beyond this row. Null with no season that has a row of
    /// its own.
    pub whole_show: Option<WholeShow>,
    /// RFC 3339, UTC: when its newest file came.
    #[schemars(with = "bowerbird_core::Timestamp")]
    pub added_at: String,
    /// Null for what is kept.
    #[schemars(with = "Option<bowerbird_core::Timestamp>")]
    pub marked_at: Option<String>,
    /// Null until a person or the timer approves it.
    #[schemars(with = "Option<bowerbird_core::Timestamp>")]
    pub approved_at: Option<String>,
    /// When the timer approves it; null once approved and while the timer is off.
    #[schemars(with = "Option<bowerbird_core::Timestamp>")]
    pub approves_at: Option<String>,
    /// A kept season, which its show's mark leaves out.
    pub keep: bool,
    /// Room is needed, and why the last look did not delete it all the same. Null otherwise.
    pub not_deleted: Option<NotDeleted>,
}

/// A marked show together with its seasons that have a row of their own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct WholeShow {
    /// Of every file its approval covers: all but those of the kept seasons.
    pub bytes: u64,
    /// The seasons with a row of their own that its approval covers too.
    pub seasons: BTreeSet<u32>,
    /// The kept seasons, which its approval leaves out.
    pub kept: BTreeSet<u32>,
}

text_enum! {
    /// Why something approved for cleanup stays while room is needed.
    #[derive(PartialOrd, Ord)]
    pub enum NotDeleted ("reason not deleted") {
        /// Shadow is on, which deletes no files.
        Shadow = "shadow",
        /// Larger than the whole of `cleanup.delete_at_most`.
        OverLimit = "over_limit",
        /// Larger than what is left of `cleanup.delete_at_most` now.
        LimitReached = "limit_reached",
        /// A Media path of its files is not loaded.
        NotLoaded = "not_loaded",
        /// A folder of its files cannot be written.
        ReadOnly = "read_only",
        /// A download of the Title is moving into the Library.
        Moving = "moving",
        /// A file is not the size recorded: the next scan reads it.
        Changed = "changed",
        /// Its files also hold an episode of another season.
        Shared = "shared",
        /// The Guard refused every file: a link, or also another Title's.
        Refused = "refused",
        /// None of its files is at its path.
        NotFound = "not_found",
    }
}

/// What one delete takes: a film, one season, or with no `season` a show's episodes of none.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Unit {
    pub title_id: TitleId,
    pub season: Option<u32>,
}

/// A [`Unit`] that is approved, by its own mark or its show's, not kept, and has files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Approved {
    pub unit: Unit,
    /// By the whole show's mark: its new episodes go off too.
    pub by_show: bool,
    /// Unix seconds.
    pub approved_at: i64,
    /// RFC 3339, UTC: when its newest file came.
    pub added_at: String,
    pub bytes: u64,
    /// Each file's Media path and its path there.
    pub files: BTreeSet<(MediaPathId, LibraryPath)>,
}

/// Everything approved, the one added first on top. An approved show is its seasons.
pub fn approved(connection: &Connection) -> Result<Vec<Approved>, StoreError> {
    let all = all(connection)?;
    let marked: Vec<&TitleId> = (all.iter())
        .filter(|(_, rows)| rows.values().any(|row| row.approved_at.is_some()))
        .map(|(id, _)| id)
        .collect();
    let mut held = held(connection, &marked)?;
    let mut approved = Vec::new();
    for title_id in marked {
        let (rows, held) = (&all[title_id], held.remove(title_id).unwrap_or_default());
        let mut units: BTreeMap<Option<u32>, Vec<&Held>> = BTreeMap::new();
        for file in &held {
            units.entry(file.season).or_default().push(file);
        }
        for (season, files) in units {
            let approval = |at| {
                (rows.get(at))
                    .filter(|row: &&Cleanup| row.marked_at.is_some())
                    .and_then(|row| row.approved_at)
            };
            let (own, show) = (approval(&season), approval(&None));
            let (Some(approved_at), false) =
                (own.into_iter().chain(show).min(), is_kept(rows, season))
            else {
                continue;
            };
            let Some(added_at) = newest_of(files.iter().copied()) else {
                continue;
            };
            approved.push(Approved {
                unit: Unit {
                    title_id: title_id.clone(),
                    season,
                },
                by_show: show.is_some(),
                approved_at,
                added_at: added_at.to_owned(),
                bytes: bytes_of(files.iter().copied()),
                files: (files.iter())
                    .map(|file| {
                        let (media_path_id, path) = file.path.clone();
                        (MediaPathId::new(media_path_id), LibraryPath::new(path))
                    })
                    .collect(),
            });
        }
    }
    approved.sort_by(|a, b| (&a.added_at, &a.unit).cmp(&(&b.added_at, &b.unit)));
    Ok(approved)
}

/// The next of `approved` to delete: the first that is no larger than what is left of `limit`
/// after `spent` bytes, and that nothing `stops`. `passed` gets each before it, with why it stays.
/// `stops` is asked only of one that fits.
pub fn next<'a, E>(
    approved: impl IntoIterator<Item = &'a Approved>,
    (spent, limit): (u64, u64),
    mut stops: impl FnMut(&Approved) -> Result<Option<NotDeleted>, E>,
    passed: &mut BTreeMap<Unit, NotDeleted>,
) -> Result<Option<&'a Approved>, E> {
    for one in approved {
        let why = if one.bytes > limit {
            Some(NotDeleted::OverLimit)
        } else if one.bytes > limit.saturating_sub(spent) {
            Some(NotDeleted::LimitReached)
        } else {
            stops(one)?
        };
        let Some(why) = why else {
            return Ok(Some(one));
        };
        passed.insert(one.unit.clone(), why);
    }
    Ok(None)
}

/// Wants nothing of the unit any more, whatever wanted it since its mark. Runs in the caller's
/// transaction, which publishes the Events.
pub fn unselect(
    connection: &Connection,
    approved: &Approved,
    by: &str,
) -> Result<Vec<LoggedEvent>, StoreError> {
    let Unit { title_id, season } = &approved.unit;
    let today = date::today();
    let is_show = want::title(connection, title_id)?.kind.is_show();
    let (_, logged) = if let Some(season) = season {
        let change = SeasonChange {
            unwanted: BTreeSet::from([*season]),
            new_episodes: approved.by_show.then_some(false),
            ..SeasonChange::default()
        };
        want::change_seasons(connection, title_id, &change, &today, by)?
    } else if is_show {
        let Some(want) = want::of_title(connection, title_id)? else {
            return Ok(Vec::new());
        };
        let parts = want::parts(connection, title_id)?;
        let scope = want.scope.without_seasonless(&parts);
        want::ask_scope(connection, title_id, &scope, &today, by)?
    } else {
        want::ask_scope(connection, title_id, &Scope::nothing(), &today, by)?
    };
    Ok(logged)
}

/// Whether a Download with a Part of the unit moves into the Library.
pub fn is_moving(
    connection: &Connection,
    unplaceable_of: &UnplaceableOf,
    unit: &Unit,
) -> Result<bool, StoreError> {
    let moving = want::moving(connection, unplaceable_of, &unit.title_id)?;
    if moving.is_empty() {
        return Ok(false);
    }
    let parts = want::parts(connection, &unit.title_id)?;
    Ok((parts.iter())
        .filter(|part| part.season == unit.season)
        .any(|part| moving.iter().any(|job| job.part_ids.contains(&part.id))))
}

/// Whether nothing of the Title is wanted, no new episode either. An ended show has none to come,
/// whatever its New episodes says: no page shows it then.
pub fn wants_nothing(connection: &Connection, title_id: &TitleId) -> Result<bool, StoreError> {
    let Some(want) = want::of_title(connection, title_id)? else {
        return Ok(true);
    };
    let parts = want::parts(connection, title_id)?;
    let seasons: BTreeSet<Option<u32>> = parts.iter().map(|part| part.season).collect();
    let more =
        want.scope.future && want::title(connection, title_id)?.status != Some(ShowStatus::Ended);
    Ok(want.scope.is_empty()
        || (!more && (seasons.iter()).all(|season| want.scope.wanted_of(*season, &parts) == 0)))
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

/// Whether a mark on `season` covers `file`: a show's leaves out its kept seasons.
fn covers(rows: &Rows, season: Option<u32>, file: &Held) -> bool {
    match season {
        None => !is_kept(rows, file.season),
        season => file.season == season,
    }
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

/// The row of `season`'s mark and, for a season, that of its show's.
fn marks(rows: &Rows, season: Option<u32>) -> impl Iterator<Item = &Cleanup> {
    let show = season.and(rows.get(&None));
    let own = rows.get(&season).filter(|row| row.marked_at.is_some());
    own.into_iter()
        .flat_map(move |own| [Some(own), show])
        .flatten()
}

/// When the mark on `season` was approved: a whole show's approval is of its seasons' marks too.
fn approved_at(rows: &Rows, season: Option<u32>) -> Option<i64> {
    marks(rows, season).filter_map(|row| row.approved_at).min()
}

/// When the timer approves the mark on `season`. `after`: its wait in seconds, `None` while it is
/// off.
fn approves_at(rows: &Rows, season: Option<u32>, after: Option<i64>) -> Option<String> {
    let after = after.filter(|_| approved_at(rows, season).is_none())?;
    let marked_at = marks(rows, season).filter_map(|row| row.marked_at).min()?;
    Some(date::timestamp(marked_at.saturating_add(after)))
}

/// Whether a mark covers `season`, its own or its show's.
fn is_marked(rows: &Rows, season: Option<u32>) -> bool {
    let marked = |at| (rows.get(at)).is_some_and(|row: &Cleanup| row.marked_at.is_some());
    marked(&season) || (marked(&None) && !is_kept(rows, season))
}

/// Whether the Title has files, and marks cover them all.
pub fn is_all_marked(connection: &Connection, title_id: &TitleId) -> Result<bool, StoreError> {
    let rows = rows_of(connection, title_id)?;
    let held = held(connection, &[title_id])?.remove(title_id);
    let held = held.unwrap_or_default();
    Ok(!held.is_empty() && held.iter().all(|file| is_marked(&rows, file.season)))
}

/// The Title's seasons a mark covers, for a refresh: nothing more is wanted of them, episodes
/// announced later included.
pub(crate) fn marked_of(
    connection: &Connection,
    title_id: &TitleId,
) -> Result<impl Fn(Option<u32>) -> bool + use<>, StoreError> {
    let rows = rows_of(connection, title_id)?;
    Ok(move |season| is_marked(&rows, season))
}

/// The Title's marks and Keeps, the whole one first. `after` as [`pending`]'s.
pub fn of_title(
    connection: &Connection,
    title_id: &TitleId,
    after: Option<i64>,
) -> Result<Vec<CleanupState>, StoreError> {
    let rows = rows_of(connection, title_id)?;
    Ok((rows.iter())
        .map(|(&season, row)| CleanupState {
            season,
            marked_at: row.marked_at.map(date::timestamp),
            approved_at: approved_at(&rows, season).map(date::timestamp),
            approves_at: approves_at(&rows, season, after),
            keep: row.keep,
        })
        .collect())
}

/// Whether the automations may mark it: it has a file, and is not marked or kept.
pub(crate) fn can_mark(
    connection: &Connection,
    title_id: &TitleId,
    season: Option<u32>,
) -> Result<bool, StoreError> {
    let rows = rows_of(connection, title_id)?;
    if is_kept(&rows, season) || rows.get(&season).is_some_and(|row| row.marked_at.is_some()) {
        return Ok(false);
    }
    let held = held(connection, &[title_id])?.remove(title_id);
    Ok((held.iter().flatten()).any(|file| covers(&rows, season, file)))
}

/// Marks the film, show or season for `automation`, by its name, and wants nothing of it any more.
/// Nothing where [`can_mark`] says no, or while a Download of it moves into the Library, which
/// nothing stops: the next pass marks it. Runs in the caller's transaction, which publishes the
/// Events.
pub(crate) fn mark(
    connection: &Connection,
    title_id: &TitleId,
    season: Option<u32>,
    automation: &str,
    unplaceable_of: &UnplaceableOf,
    now: i64,
) -> Result<Vec<LoggedEvent>, StoreError> {
    if !can_mark(connection, title_id, season)? {
        return Ok(Vec::new());
    }
    let parts = want::parts(connection, title_id)?;
    let of_it = |id: &PartId| {
        (parts.iter()).any(|part| part.id == *id && (season.is_none() || part.season == season))
    };
    let moving = want::moving(connection, unplaceable_of, title_id)?;
    if (moving.iter()).any(|job| job.part_ids.iter().any(of_it)) {
        return Ok(Vec::new());
    }
    let marked = Cleanup {
        marked_at: Some(now),
        ..Cleanup::default()
    };
    write(connection, title_id, season, marked)?;
    let by = By::Automation(automation);
    let title = want::title(connection, title_id)?;
    let automation = automation.to_owned();
    let event = match season {
        None => Event::TitleCleanupMarked {
            by: by.id().to_owned(),
            title,
            automation,
        },
        Some(season) => Event::SeasonCleanupMarked {
            by: by.id().to_owned(),
            title,
            season,
            automation,
        },
    };
    let mut logged = vec![event_log::append(connection, &event)?];
    let rows = rows_of(connection, title_id)?;
    let seasons = parts.iter().filter_map(|part| part.season);
    let kept: BTreeSet<u32> = (seasons.clone())
        .filter(|season| is_kept(&rows, Some(*season)))
        .collect();
    let today = date::today();
    let (_, changed) = if season.is_none() && kept.is_empty() {
        want::ask_scope(connection, title_id, &Scope::nothing(), &today, by)?
    } else {
        let change = SeasonChange {
            unwanted: match season {
                Some(season) => BTreeSet::from([season]),
                None => seasons.filter(|season| !kept.contains(season)).collect(),
            },
            new_episodes: season.is_none().then_some(false),
            ..SeasonChange::default()
        };
        want::change_seasons(connection, title_id, &change, &today, by)?
    };
    logged.extend(changed);
    Ok(logged)
}

/// Refuses `scope` for the Title's Want where it takes in what is marked: Keep comes first.
pub(crate) fn refuse_scope(
    connection: &Connection,
    title_id: &TitleId,
    scope: &Scope,
) -> Result<(), StoreError> {
    if scope.is_empty() || rows_of(connection, title_id)?.is_empty() {
        return Ok(());
    }
    let listed = want::parts(connection, title_id)?;
    let seasons: BTreeSet<Option<u32>> = listed.iter().map(|part| part.season).collect();
    let taken = (seasons.into_iter())
        .filter(|season| scope.includes_season(*season, Announced::Before))
        // New episodes are of the whole show.
        .chain(scope.future.then_some(None));
    refuse_marked(connection, title_id, taken)
}

/// `scope` without what is marked: an import is no Keep.
pub fn without_marked(
    connection: &Connection,
    title_id: &TitleId,
    scope: &Scope,
) -> Result<Scope, StoreError> {
    let rows = rows_of(connection, title_id)?;
    if rows.is_empty() {
        return Ok(scope.clone());
    }
    let title = want::title(connection, title_id)?;
    if !title.kind.is_show() {
        return Ok(match is_marked(&rows, None) {
            true => Scope::nothing(),
            false => scope.clone(),
        });
    }
    let listed = want::parts(connection, title_id)?;
    let unwanted = (listed.iter().filter_map(|part| part.season))
        .filter(|season| is_marked(&rows, Some(*season)))
        .collect();
    let change = SeasonChange {
        unwanted,
        ..SeasonChange::default()
    };
    Ok(Scope {
        future: scope.future && !is_marked(&rows, None),
        ..scope.with_seasons(&change, &listed, title.status, &date::today())
    })
}

/// Refuses a search of a Title marked whole that wants nothing, no kept season either.
pub fn refuse_search(connection: &Connection, title_id: &TitleId) -> Result<(), StoreError> {
    if want::of_title(connection, title_id)?.is_some_and(|want| !want.scope.is_empty()) {
        return Ok(());
    }
    refuse_marked(connection, title_id, [None])
}

/// Refuses to want the film (`None`), a season or, with `None` of a show, its new episodes while a
/// mark is on it: Keep comes first.
pub fn refuse_marked(
    connection: &Connection,
    title_id: &TitleId,
    seasons: impl IntoIterator<Item = Option<u32>>,
) -> Result<(), StoreError> {
    let rows = rows_of(connection, title_id)?;
    for season in seasons {
        if is_marked(&rows, season) {
            let named = named(&want::title(connection, title_id)?, season);
            let why = format!("{named} is marked for cleanup: keep it first");
            return Err(StoreError::Conflict(why));
        }
    }
    Ok(())
}

/// A person's approval of a mark, a whole show's of its seasons' marks too; nothing where it is
/// approved already. Runs in the caller's transaction, which publishes the Event.
pub fn approve(
    connection: &Connection,
    title_id: &TitleId,
    season: Option<u32>,
    now: i64,
    by: &str,
) -> Result<Option<LoggedEvent>, StoreError> {
    let title = want::title(connection, title_id)?;
    let rows = rows_of(connection, title_id)?;
    let row = rows.get(&season).copied().unwrap_or_default();
    if row.marked_at.is_none() {
        return Err(not_marked(&title, season));
    }
    if approved_at(&rows, season).is_some() {
        return Ok(None);
    }
    approve_row(connection, title, season, row, now, Some(by)).map(Some)
}

fn not_marked(title: &Title, season: Option<u32>) -> StoreError {
    StoreError::Conflict(format!(
        "{} is not marked for cleanup",
        named(title, season)
    ))
}

/// The timer: approves each mark at least `after` seconds old. Runs in the caller's transaction,
/// which publishes the Events.
pub fn approve_older(
    connection: &Connection,
    now: i64,
    after: i64,
) -> Result<Vec<LoggedEvent>, StoreError> {
    let mut logged = Vec::new();
    for (title_id, mut rows) in all(connection)? {
        // The whole show first: its approval is of its seasons too.
        for season in rows.keys().copied().collect::<Vec<_>>() {
            let row = rows[&season];
            let due = (row.marked_at).is_some_and(|at| now.saturating_sub(at) >= after);
            if due && approved_at(&rows, season).is_none() {
                let title = want::title(connection, &title_id)?;
                logged.push(approve_row(connection, title, season, row, now, None)?);
                let approved_at = Some(now);
                rows.insert(season, Cleanup { approved_at, ..row });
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

/// Keeps the marked film, show or season: its marks and approvals end, no automation marks it
/// again, and it is wanted, a show by the seasons that have files. A Title with no Profile, or
/// with no Want and no match, wants nothing yet. Refused with no mark on it, and nothing where it is kept already.
/// Runs in the caller's transaction, which publishes the Events; answers whether it is wanted
/// anew.
pub fn keep(
    connection: &Connection,
    title_id: &TitleId,
    season: Option<u32>,
    by: &str,
) -> Result<(Vec<LoggedEvent>, bool), StoreError> {
    let title = want::title(connection, title_id)?;
    let rows = rows_of(connection, title_id)?;
    if is_kept(&rows, season) {
        return Ok((Vec::new(), false));
    }
    if !is_marked(&rows, season) {
        return Err(not_marked(&title, season));
    }
    if season.is_none() {
        unmark_all(connection, title_id)?;
    }
    let kept = Cleanup {
        keep: true,
        ..Cleanup::default()
    };
    write(connection, title_id, season, kept)?;
    settle(connection, title_id)?;
    let (is_show, wantable) = (title.kind.is_show(), title.profile_id.is_some());
    let event = match season {
        None => Event::TitleKept {
            by: by.to_owned(),
            title,
        },
        Some(season) => Event::SeasonKept {
            by: by.to_owned(),
            title,
            season,
        },
    };
    let mut logged = vec![event_log::append(connection, &event)?];
    let unknown =
        want::of_title(connection, title_id)?.is_none() && want::has_no_id(connection, title_id)?;
    if !wantable || unknown {
        return Ok((logged, false));
    }
    let today = date::today();
    let (_, wanted) = if is_show {
        let files = held(connection, &[title_id])?.remove(title_id);
        let change = SeasonChange {
            wanted: match season {
                Some(season) => BTreeSet::from([season]),
                None => (files.iter().flatten())
                    .filter_map(|file| file.season)
                    .collect(),
            },
            ..SeasonChange::default()
        };
        want::change_seasons(connection, title_id, &change, &today, by)?
    } else {
        want::ask_scope(connection, title_id, &Scope::default(), &today, by)?
    };
    let anew = !wanted.is_empty();
    logged.extend(wanted);
    Ok((logged, anew))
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
    let ended =
        (rows.keys()).filter(|season| !held.iter().any(|file| covers(&rows, **season, file)));
    unmark(connection, title_id, ended.copied())
}

/// Ends the marks and approvals of `seasons`, `None` the film's or whole show's; Keep stays.
fn unmark(
    connection: &Connection,
    title_id: &TitleId,
    seasons: impl IntoIterator<Item = Option<u32>>,
) -> Result<(), StoreError> {
    let rows = rows_of(connection, title_id)?;
    for season in seasons {
        let kept = Cleanup {
            keep: rows.get(&season).is_some_and(|row| row.keep),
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

/// Whether `season` says otherwise than the row of its marked show: kept, or approved while the
/// show waits, or approved sooner by the timer. `after` as [`pending`]'s.
fn differs_from_show(rows: &Rows, season: Option<u32>, after: Option<i64>) -> bool {
    let show = rows.get(&None).filter(|show| show.marked_at.is_some());
    let own = season.and_then(|_| rows.get(&season));
    let says = |at| {
        (
            approved_at(rows, at).is_some(),
            approves_at(rows, at, after),
        )
    };
    show.is_some() && own.is_some_and(|own| own.keep || says(season) != says(None))
}

/// The marked show of `held` with its seasons that have a row of their own; `None` without one.
fn whole_show(rows: &Rows, held: &[Held], after: Option<i64>) -> Option<WholeShow> {
    let (kept, seasons): (BTreeSet<u32>, BTreeSet<u32>) = (held.iter())
        .filter(|file| differs_from_show(rows, file.season, after))
        .filter_map(|file| file.season)
        .partition(|&season| is_kept(rows, Some(season)));
    (!kept.is_empty() || !seasons.is_empty()).then(|| WholeShow {
        bytes: bytes_of(held.iter().filter(|file| covers(rows, None, file))),
        seasons,
        kept,
    })
}

/// What is marked, the one added first on top. A show marked whole is one row, and each season that
/// [`differs_from_show`] one of its own. `after`: the timer's wait in seconds, `None` while it is
/// off.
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
        let show_marked = rows.get(&None).is_some_and(|row| row.marked_at.is_some());
        for (&season, row) in rows {
            let has_row = match season {
                Some(_) if show_marked => differs_from_show(rows, season, after),
                _ => row.marked_at.is_some(),
            };
            if !has_row {
                continue;
            }
            let files: Vec<&Held> = (held.iter())
                .filter(|file| match season {
                    None => !differs_from_show(rows, file.season, after),
                    season => file.season == season,
                })
                .collect();
            let Some(added_at) = newest_of(files.iter().copied()) else {
                continue;
            };
            pending.push(Pending {
                title: want::title(connection, title_id)?,
                season,
                bytes: bytes_of(files.iter().copied()),
                whole_show: (season.is_none())
                    .then(|| whole_show(rows, &held, after))
                    .flatten(),
                added_at: added_at.to_owned(),
                marked_at: row.marked_at.map(date::timestamp),
                approved_at: approved_at(rows, season).map(date::timestamp),
                approves_at: approves_at(rows, season, after),
                keep: row.keep,
                not_deleted: None,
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
    use bowerbird_core::id::{JobId, MediaFileId, ProfileId};
    use bowerbird_core::plugin::{PartMetadata, ReleaseDates, TitleMetadata};
    use bowerbird_core::want::Selection;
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
        let marked = mark(c, title, season, "Old", &want::all_placeable(), at).unwrap();
        !marked.is_empty()
    }

    /// Whether anything of it is wanted anew.
    fn keeps(c: &Connection, title: &TitleId, season: Option<u32>) -> bool {
        keep(c, title, season, "a").unwrap().1
    }

    /// The seasons wanted, and whether new episodes are.
    fn wants(c: &Connection, title: &TitleId) -> (Vec<Option<u32>>, bool) {
        let scope = want::of_title(c, title).unwrap().unwrap().scope;
        let parts = want::parts(c, title).unwrap();
        let seasons: BTreeSet<_> = parts.iter().map(|part| part.season).collect();
        let wanted = (seasons.into_iter())
            .filter(|season| scope.wanted_of(*season, &parts) > 0)
            .collect();
        (wanted, scope.future)
    }

    /// The Marrow of [`held_show`] with all of it wanted, new episodes too.
    fn wanted_show(c: &mut Connection) -> TitleId {
        let title = held_show(c);
        let all = Scope {
            future: true,
            ..Scope::seasons([1, 2, 3].into(), true)
        };
        want::ask_scope(c, &title, &all, "2026-01-01", "a").unwrap();
        title
    }

    /// Each row as (season, marked day before now, approved, kept).
    fn stands(c: &Connection, title: &TitleId) -> Vec<(Option<u32>, Option<i64>, bool, bool)> {
        let rows = rows_of(c, title).unwrap();
        (rows.iter())
            .map(|(&season, row)| {
                let marked = row.marked_at.map(|at| (NOW - at) / DAY);
                (
                    season,
                    marked,
                    approved_at(&rows, season).is_some(),
                    row.keep,
                )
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
            assert_eq!(waiting(c), [None, Some(1)], "approved while its show waits");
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
            keeps(c, &title, Some(1));
            assert_eq!(
                refused(c, Some(1)),
                "Marrow season 1 is not marked for cleanup",
                "it is kept"
            );
            assert!(approve(c, &title, Some(2), NOW, "a").unwrap().is_some());
            assert!(
                approve(c, &title, Some(2), NOW, "a").unwrap().is_none(),
                "twice"
            );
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
            keeps(c, &title, Some(2));
            let approved = |c: &Connection, now| approve_older(c, now, 14 * DAY).unwrap();
            let first = approved(c, NOW);
            assert!(
                matches!(&first[..], [logged] if matches!(&logged.event,
                    Event::TitleCleanupApproved { by: None, title } if title.id == film)),
                "{first:?}"
            );
            assert_eq!(approved(c, NOW).len(), 0, "once");
            assert_eq!(approved(c, NOW + 1).len(), 1);
            assert_eq!(approved(c, NOW + 90 * DAY).len(), 0, "season 2 is kept");
        });
    }

    #[test]
    fn the_timer_approves_a_show_once_with_its_seasons() {
        with(|c| {
            let title = held_show(c);
            marked(c, &title, Some(1), NOW - 2 * DAY);
            marked(c, &title, None, NOW - 14 * DAY);
            let approves = |c: &Connection| -> Vec<_> {
                let pending = pending(c, Some(14 * DAY)).unwrap();
                pending.into_iter().map(|one| one.approves_at).collect()
            };
            let due = Some(date::timestamp(NOW));
            assert_eq!(approves(c), [due]);
            assert_eq!(approve_older(c, NOW, 14 * DAY).unwrap().len(), 1);
            marked(c, &title, Some(2), NOW);
            assert_eq!(approves(c), [None], "one marked since is in it");
            assert_eq!(approve_older(c, NOW + 90 * DAY, 14 * DAY).unwrap().len(), 0);
        });
    }

    #[test]
    fn a_mark_wants_nothing_of_what_it_is_on() {
        with(|c| {
            let film = film(c);
            hold(c, &film, None, "a.mkv", GB, NOW);
            marked(c, &film, None, NOW);
            assert_eq!(wants(c, &film), (vec![], false));
            // A season that is over leaves the rest wanted, one still airing stops new episodes.
            let title = wanted_show(c);
            hold(c, &title, Some((3, 1)), "31.mkv", GB, NOW);
            marked(c, &title, Some(1), NOW);
            assert_eq!(wants(c, &title), (vec![Some(2), Some(3)], true));
            marked(c, &title, Some(3), NOW);
            assert_eq!(wants(c, &title), (vec![Some(2)], false));
            assert_eq!(narrowed(c), ["title.scope_updated Old"; 2]);
        });
    }

    /// What marks logged of a Want, each with its automation.
    fn narrowed(c: &Connection) -> Vec<String> {
        crate::testing::ids(
            c,
            "SELECT name || ' ' || (payload ->> 'automation') FROM event
             WHERE name IN ('title.scope_updated', 'title.request_canceled')
                 AND payload ->> 'by' = 'automation' ORDER BY seq",
        )
    }

    #[test]
    fn a_mark_logs_a_cancel_only_of_what_ran() {
        for (state, logged) in [("done", 0), ("running", 1)] {
            with(|c| {
                let title = wanted_show(c);
                c.execute(
                    "INSERT INTO job (id, title_id, body) VALUES (?1, ?2, json_object('state', ?3))",
                    (JobId::generate(), &title, state),
                )
                .unwrap();
                marked(c, &title, None, NOW);
                assert_eq!(wants(c, &title), (vec![], false), "{state}");
                let expected = vec!["title.request_canceled Old"; logged];
                assert_eq!(narrowed(c), expected, "{state}");
            });
        }
    }

    #[test]
    fn a_marked_show_wants_nothing_and_keep_wants_the_seasons_with_files() {
        with(|c| {
            let title = wanted_show(c);
            marked(c, &title, None, NOW);
            assert_eq!(wants(c, &title), (vec![], false));
            assert!(keeps(c, &title, None));
            assert_eq!(wants(c, &title), (vec![Some(1), Some(2)], false));
            assert_eq!(stands(c, &title), [(None, None, false, true)]);
            assert!(!marked(c, &title, None, NOW), "never again");
            assert!(!marked(c, &title, Some(1), NOW), "nor a season of it");
        });
    }

    #[test]
    fn keep_wants_a_season_whatever_it_was_before() {
        with(|c| {
            // Only season 3 is wanted.
            let title = held_show(c);
            marked(c, &title, Some(1), NOW);
            approve(c, &title, Some(1), NOW, "a").unwrap();
            assert!(keeps(c, &title, Some(1)));
            assert_eq!(wants(c, &title), (vec![Some(1), Some(3)], false));
            assert_eq!(stands(c, &title), [(Some(1), None, false, true)]);
            assert!(!keeps(c, &title, Some(1)), "kept already");
            assert!(!marked(c, &title, Some(1), NOW), "never again");
        });
    }

    /// A show marked whole leaves what is kept alone, and ends once all of it is.
    #[test]
    fn a_kept_season_stays_wanted_under_its_shows_mark() {
        with(|c| {
            let title = wanted_show(c);
            marked(c, &title, Some(1), NOW);
            keeps(c, &title, Some(1));
            assert!(marked(c, &title, None, NOW));
            assert_eq!(wants(c, &title), (vec![Some(1)], false));
            keeps(c, &title, Some(2));
            assert_eq!(wants(c, &title), (vec![Some(1), Some(2)], false));
            assert_eq!(
                stands(c, &title),
                [(Some(1), None, false, true), (Some(2), None, false, true)]
            );
            assert!(!marked(c, &title, None, NOW), "all it holds is kept");
        });
    }

    #[test]
    fn only_what_is_marked_is_kept() {
        with(|c| {
            let (film, title) = (film(c), held_show(c));
            let refused = |title, season| match keep(c, title, season, "a") {
                Err(StoreError::Conflict(why)) => why,
                other => panic!("{other:?}"),
            };
            assert_eq!(refused(&film, None), "Salt is not marked for cleanup");
            marked(c, &title, Some(1), NOW);
            assert_eq!(
                refused(&title, Some(2)),
                "Marrow season 2 is not marked for cleanup"
            );
            assert_eq!(refused(&title, None), "Marrow is not marked for cleanup");
        });
    }

    /// Only Keep wants it again: a refresh, a new Profile or a page does not.
    #[test]
    fn nothing_more_is_wanted_of_what_is_marked() {
        with(|c| {
            let title = wanted_show(c);
            marked(c, &title, Some(2), NOW);
            let mut later = seasons();
            later.parts.push(part(Some(2), Some(3), "2020-01-01"));
            later.parts.push(part(Some(4), Some(1), "2020-01-01"));
            want::refresh_title(c, &EventBus::default(), &title, &later, "2026-01-01").unwrap();
            assert_eq!(
                wants(c, &title),
                (vec![Some(1), Some(3), Some(4)], true),
                "season 4 is new, season 2 stays out"
            );
            let refused = |seasons: &[Option<u32>]| {
                refuse_marked(c, &title, seasons.iter().copied()).is_err()
            };
            assert!(refused(&[Some(1), Some(2)]));
            assert!(!refused(&[Some(1), None]), "new episodes are of the show");
            let all = Scope::seasons(BTreeSet::from([1, 2, 3]), true);
            let imported = without_marked(c, &title, &all).unwrap();
            assert_eq!(imported, Scope::seasons(BTreeSet::from([1, 3]), true));
            assert!(refuse_scope(c, &title, &all).is_err());
            refuse_scope(c, &title, &imported).unwrap();
            marked(c, &title, None, NOW);
            assert!(refused(&[Some(1)]) && refused(&[None]));
            assert!(without_marked(c, &title, &all).unwrap().is_empty());
            let later = Scope::seasons(BTreeSet::new(), true);
            assert!(refuse_scope(c, &title, &later).is_err());
            assert!(is_all_marked(c, &title).unwrap());
            let any = ProfileId::new("any");
            assert!(
                want::ask_held_in(c, &title, &any, false, None)
                    .unwrap()
                    .is_none()
            );
        });
    }

    #[test]
    fn keep_with_no_profile_wants_nothing_yet() {
        with(|c| {
            let title = film(c);
            hold(c, &title, None, "a.mkv", GB, NOW);
            marked(c, &title, None, NOW);
            c.execute(
                "UPDATE title SET body = json_remove(body, '$.profile_id') WHERE id = ?1",
                [&title],
            )
            .unwrap();
            assert!(!keeps(c, &title, None));
            assert_eq!(wants(c, &title), (vec![], false));
            assert_eq!(stands(c, &title), [(None, None, false, true)]);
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
            keeps(c, &title, Some(1));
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
            assert_eq!(rows(c), [row("Salt", None, 3), row("Marrow", None, 5)]);
            keeps(c, &title, Some(1));
            assert_eq!(
                rows(c),
                [
                    row("Salt", None, 3),
                    row("Marrow", None, 3),
                    row("Marrow", Some(1), 3)
                ]
            );
            keeps(c, &title, Some(2));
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
            keeps(c, &title, Some(2));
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
            keeps(c, &one, Some(1));
            marked(c, &other, None, NOW);
            keeps(c, &other, None);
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
            keeps(c, &title, None);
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
            keeps(c, &title, Some(1));
            let mut other = seasons();
            other.ids.tmdb_id = Some(3);
            want::rematch(c, &title, &other, "2026-01-01", None).unwrap();
            assert_eq!(stands(c, &title), [(Some(1), None, false, true)]);
        });
    }

    /// Holds a file of 5 bytes for the episode of no season.
    fn hold_seasonless(c: &Connection, title: &TitleId) {
        let special = (want::parts(c, title).unwrap().into_iter())
            .find(|part| part.season.is_none())
            .unwrap();
        c.execute(
            "INSERT INTO media_file (id, part_id, media_path_id, path, body) VALUES (?1, ?2,
                 'media', '7.mkv', json_object('bytes', 5, 'added_at', ?3))",
            (
                MediaFileId::generate(),
                special.id,
                date::timestamp(NOW - 70 * DAY),
            ),
        )
        .unwrap();
    }

    /// An approved show is its seasons and its episodes of none, each by its newest file.
    #[test]
    fn an_approved_show_goes_part_by_part() {
        with(|c| {
            let mut metadata = seasons();
            metadata.parts.push(part(None, Some(7), "2020-01-01"));
            let title = add(c, &metadata, Scope::default());
            hold(c, &title, Some((1, 1)), "11.mkv", GB, NOW - 90 * DAY);
            hold(c, &title, Some((1, 2)), "12.mkv", GB, NOW - 10 * DAY);
            hold(c, &title, Some((2, 1)), "21.mkv", GB, NOW - 50 * DAY);
            hold_seasonless(c, &title);
            assert!(marked(c, &title, None, NOW));
            assert!(approved(c).unwrap().is_empty(), "marked alone");
            approve(c, &title, None, NOW, "a").unwrap();
            let units: Vec<_> = (approved(c).unwrap().iter())
                .map(|one| (one.unit.season, one.bytes, one.by_show))
                .collect();
            let all = [
                (None, 5, true),
                (Some(2), GB, true),
                (Some(1), 2 * GB, true),
            ];
            assert_eq!(units, all);
        });
    }

    /// Episodes of no season that go are wanted no more, of a show that wants all of itself too.
    /// A kept season stays wanted.
    #[test]
    fn deleted_episodes_of_no_season_are_wanted_no_more() {
        let chosen = |seasons: &[u32]| Selection::Chosen {
            seasons: seasons.iter().copied().collect(),
            seasonless: true,
        };
        for (listed, selection, left) in [
            (vec![], Selection::All, vec![]),
            (seasons().parts, chosen(&[]), vec![]),
            (seasons().parts, chosen(&[2]), vec![Some(2)]),
        ] {
            with(|c| {
                let mut metadata = seasons();
                metadata.parts = listed.clone();
                metadata.parts.push(part(None, Some(7), "2020-01-01"));
                let title = add(c, &metadata, Scope::default());
                hold_seasonless(c, &title);
                assert!(marked(c, &title, None, NOW));
                approve(c, &title, None, NOW, "a").unwrap();
                if !left.is_empty() {
                    keep(c, &title, Some(2), "a").unwrap();
                }
                // The mark wanted nothing more; a delete says so again whatever changed since.
                let scope = Scope {
                    selection: selection.clone(),
                    future: false,
                    specials: false,
                };
                c.execute(
                    "UPDATE want SET body = json_patch(body, ?2) WHERE title_id = ?1",
                    (&title, serde_json::to_string(&scope).unwrap()),
                )
                .unwrap();
                assert!(!wants_nothing(c, &title).unwrap());
                unselect(c, &approved(c).unwrap()[0], "a").unwrap();
                assert_eq!(wants(c, &title), (left.clone(), false));
                assert_eq!(wants_nothing(c, &title).unwrap(), left.is_empty());
            });
        }
    }

    /// Made-up sizes, limits and stops: what is taken always fits, nothing before it did, and what
    /// is passed over says why.
    #[test]
    fn the_next_is_the_first_that_fits_and_may_go() {
        let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut random = |below: u64| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state % below
        };
        for _ in 0..2_000 {
            let (limit, spent) = (random(50), random(60));
            let all: Vec<(Approved, bool)> = (0..random(7))
                .map(|_| {
                    let one = Approved {
                        unit: Unit {
                            title_id: TitleId::generate(),
                            season: None,
                        },
                        by_show: false,
                        approved_at: NOW,
                        added_at: String::new(),
                        bytes: 1 + random(40),
                        files: BTreeSet::new(),
                    };
                    (one, random(3) == 0)
                })
                .collect();
            let is_stopped = |one: &Approved| {
                let stops = all
                    .iter()
                    .find(|(other, _)| other == one)
                    .is_some_and(|(_, s)| *s);
                Ok::<_, ()>(stops.then_some(NotDeleted::ReadOnly))
            };
            let mut passed = BTreeMap::new();
            let ones = all.iter().map(|(one, _)| one);
            let taken = next(ones, (spent, limit), is_stopped, &mut passed).unwrap();
            let fits = |bytes: u64| spent + bytes <= limit;
            let first = all
                .iter()
                .position(|(one, stops)| fits(one.bytes) && !stops);
            assert_eq!(taken, first.map(|at| &all[at].0));
            let before = &all[..first.unwrap_or(all.len())];
            assert_eq!(passed.len(), before.len());
            for (one, _) in before {
                let why = match one.bytes {
                    bytes if bytes > limit => NotDeleted::OverLimit,
                    bytes if !fits(bytes) => NotDeleted::LimitReached,
                    _ => NotDeleted::ReadOnly,
                };
                assert_eq!(passed[&one.unit], why);
            }
        }
    }
}
