//! Want, Title and Part rows.

use std::collections::{HashMap, HashSet};
use std::str::FromStr;

use bowerbird_core::id::{LibraryId, PartId, ProfileId, TitleId, WantId};
use bowerbird_core::plugin::{DownloadProgress, PartMetadata, ReleaseDates, TitleMetadata};
use bowerbird_core::title::comparable;
use bowerbird_core::{
    AbsoluteNumbers, Announced, Event, EventBus, ExternalIds, FileNumbering, Kind, Part,
    PartChange, PartState, Scope, Selection, StoredWantState, Title, Want, WantState,
};
use rusqlite::types::Type;
use rusqlite::{Connection, OptionalExtension, Row};
use schemars::JsonSchema;
use serde::Serialize;

use crate::event_log;
use crate::store::StoreError;

/// A Want to add, with the Title as the user named it.
#[derive(Debug, Clone)]
pub struct NewWant {
    pub kind: Kind,
    pub name: String,
    pub year: Option<u16>,
    pub ids: ExternalIds,
    pub scope: Scope,
    pub profile_id: ProfileId,
    pub library_id: LibraryId,
}

/// Adds the Want, `pending` until a metadata source matches it, and publishes
/// `want_added` once committed. It reuses a Title that is the same as the one named, such
/// as one `library_scan` adopted or a cancelled Want held, so files on disk are not fetched
/// again; one another Want still holds is refused ([`refuse_held`]).
pub fn add(
    connection: &mut Connection,
    bus: &EventBus,
    input: NewWant,
) -> Result<Want, StoreError> {
    check_scope(input.kind, &input.scope)?;
    let transaction = connection.transaction()?;
    let named = Named {
        kind: input.kind,
        name: &input.name,
        year: input.year,
        ids: &input.ids,
    };
    let title_id = match find_title(&transaction, &named, None)? {
        Some(id) => {
            refuse_held(&transaction, id, None)?;
            set_missing_ids(&transaction, id, &input.ids)?;
            // A scan guessed the show Kind; the person adding the Want knows it.
            set_kind(&transaction, id, input.kind)?;
            id
        }
        None => insert_title(&transaction, &named)?,
    };
    transaction.execute(
        "INSERT INTO want (title_id, scope, profile_id, library_id, state)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        (
            title_id.get(),
            serde_json::to_string(&input.scope)?,
            input.profile_id.as_str(),
            input.library_id.as_str(),
            StoredWantState::Pending.as_str(),
        ),
    )?;
    let want = get(&transaction, WantId::new(transaction.last_insert_rowid()))?;
    let event = event_log::append(&transaction, &Event::WantAdded { want: want.clone() })?;
    transaction.commit()?;
    bus.publish(event);
    Ok(want)
}

/// Fills a pending Want's Title from a metadata source and adds the Parts it lacks, each
/// `missing` or `unreleased` by its release dates on `today`. When the metadata names
/// another Title that is the same, the Want moves to that one and its own empty Title is
/// dropped. The Want leaves `pending`, so its state derives from the Parts from now on.
/// Publishes `want_matched`.
pub fn match_title(
    connection: &mut Connection,
    bus: &EventBus,
    id: WantId,
    metadata: &TitleMetadata,
    today: &str,
) -> Result<Want, StoreError> {
    let transaction = connection.transaction()?;
    let mut want = get(&transaction, id)?;
    if want.state != WantState::Pending {
        return Err(StoreError::Conflict(format!(
            "want {id} is {}, not pending",
            want.state
        )));
    }
    if metadata.kind != want.title.kind {
        return Err(StoreError::Conflict(format!(
            "want {id} is a {}, the match a {}",
            want.title.kind, metadata.kind
        )));
    }
    let named = Named {
        kind: metadata.kind,
        name: &metadata.name,
        year: metadata.year,
        ids: &metadata.ids,
    };
    if let Some(same) = find_title(&transaction, &named, Some(want.title.id))? {
        refuse_held(&transaction, same, Some(id))?;
        let own = want.title.id;
        transaction.execute(
            "UPDATE want SET title_id = ?2 WHERE id = ?1",
            (id.get(), same.get()),
        )?;
        transaction.execute(
            "DELETE FROM title WHERE id = ?1
             AND NOT EXISTS (SELECT 1 FROM want WHERE title_id = ?1)
             AND NOT EXISTS (SELECT 1 FROM part WHERE title_id = ?1)",
            [own.get()],
        )?;
        set_kind(&transaction, same, metadata.kind)?;
        want = get(&transaction, id)?;
    }
    transaction.execute(
        "UPDATE title SET name = ?2, year = COALESCE(?3, year), tmdb_id = COALESCE(?4, tmdb_id),
         imdb_id = COALESCE(?5, imdb_id), tvdb_id = COALESCE(?6, tvdb_id),
         poster = COALESCE(?7, poster), aliases = ?8 WHERE id = ?1",
        (
            want.title.id.get(),
            &metadata.name,
            metadata.year,
            sql_id(metadata.ids.tmdb_id)?,
            &metadata.ids.imdb_id,
            sql_id(metadata.ids.tvdb_id)?,
            &metadata.poster,
            aliases_json(&metadata.aliases)?,
        ),
    )?;
    // A reused Title may hold Parts already: what a scan adopted, or a cancelled Want's
    // Parts, skipped under its Scope rather than this one's.
    merge_parts(&transaction, &want, metadata, Announced::Before, today)?;
    apply_scope(&transaction, want.title.id, &want.scope, today)?;
    transaction.execute("UPDATE want SET state = NULL WHERE id = ?1", [id.get()])?;
    let want = get(&transaction, id)?;
    let event = event_log::append(&transaction, &Event::WantMatched { want: want.clone() })?;
    transaction.commit()?;
    bus.publish(event);
    Ok(want)
}

/// What [`refresh_title`] changed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Refreshed {
    pub added: Vec<PartId>,
    /// Parts whose release dates changed.
    pub redated: Vec<PartId>,
}

/// Brings a matched Want's Parts up to date with its Title's metadata. A Part the
/// metadata has and the Title lacks (by season and number) is added as
/// [`Announced::Later`], so the Scope's `future` decides; an existing Part only gets its
/// new release dates, never a new state, since it may be mid-Job or in the Library.
/// Parts the metadata dropped stay: a file may hold one.
pub fn refresh_title(
    connection: &mut Connection,
    id: WantId,
    metadata: &TitleMetadata,
    today: &str,
) -> Result<Refreshed, StoreError> {
    let transaction = connection.transaction()?;
    let want = get(&transaction, id)?;
    if want.state == WantState::Pending {
        return Err(StoreError::Conflict(format!("want {id} is pending")));
    }
    let title_id = want.title.id;
    // Ids a source learns later, such as a new show's TVDB id, fill in; none is lost.
    transaction.execute(
        "UPDATE title SET tmdb_id = COALESCE(?2, tmdb_id), imdb_id = COALESCE(?3, imdb_id),
         tvdb_id = COALESCE(?4, tvdb_id), poster = COALESCE(?5, poster),
         aliases = ?6 WHERE id = ?1",
        (
            title_id.get(),
            sql_id(metadata.ids.tmdb_id)?,
            &metadata.ids.imdb_id,
            sql_id(metadata.ids.tvdb_id)?,
            &metadata.poster,
            aliases_json(&metadata.aliases)?,
        ),
    )?;
    let refreshed = merge_parts(&transaction, &want, metadata, Announced::Later, today)?;
    transaction.commit()?;
    Ok(refreshed)
}

/// Adds the metadata's Parts the Title lacks and brings the release dates of those it has
/// up to date, never their state: a Part may be mid-Job or in the Library. A seasonless
/// Part a scan adopted by air date or Absolute number gets the metadata's season and
/// number, so its media file stays with it. `redated` lists those too.
fn merge_parts(
    connection: &Connection,
    want: &Want,
    metadata: &TitleMetadata,
    announced: Announced,
    today: &str,
) -> Result<Refreshed, StoreError> {
    let existing = parts(connection, want.title.id)?;
    let absolutes = AbsoluteNumbers::new(metadata.parts.iter().map(|p| (p.season, p.number)));
    let mut taken = HashSet::new();
    let mut refreshed = Refreshed::default();
    for part in &metadata.parts {
        let absolute = absolutes.of(part.season, part.number);
        let same_number = |p: &&Part| (p.season, p.number) == (part.season, part.number);
        let seasonless = |p: &&Part| {
            p.season.is_none()
                && match p.number {
                    Some(number) => Some(number) == absolute,
                    None => {
                        p.release_dates.air.is_some()
                            && p.release_dates.air == part.release_dates.air
                    }
                }
        };
        let free = |p: &&Part| !taken.contains(&p.id);
        let same = existing
            .iter()
            .filter(free)
            .find(same_number)
            .or_else(|| existing.iter().filter(free).find(seasonless));
        let Some(known) = same else {
            refreshed
                .added
                .push(add_part(connection, want, part, announced, today)?);
            continue;
        };
        taken.insert(known.id);
        if (known.season, known.number) == (part.season, part.number)
            && known.release_dates == part.release_dates
        {
            continue;
        }
        let dates = &part.release_dates;
        connection.execute(
            "UPDATE part SET season = ?2, number = ?3, cinema = ?4, digital = ?5, physical = ?6,
             air = ?7 WHERE id = ?1",
            (
                known.id.get(),
                part.season,
                part.number,
                &dates.cinema,
                &dates.digital,
                &dates.physical,
                &dates.air,
            ),
        )?;
        refreshed.redated.push(known.id);
    }
    set_part_names(connection, want.title.id, &metadata.parts)?;
    Ok(refreshed)
}

/// Matched Wants of a show that are not cancelled, oldest first: the ones a refresh
/// looks at.
pub fn matched_shows(connection: &Connection) -> Result<Vec<Want>, StoreError> {
    let mut statement = connection.prepare(&format!(
        "{SELECT} WHERE title.kind != ?1 AND title.tmdb_id IS NOT NULL
         AND want.state IS NOT ?2 AND want.state IS NOT ?3 ORDER BY want.id"
    ))?;
    let rows = statement.query_map(
        (
            Kind::Film.as_str(),
            StoredWantState::Pending.as_str(),
            StoredWantState::Cancelled.as_str(),
        ),
        WantRow::read,
    )?;
    let mut wants = Vec::new();
    for row in rows {
        wants.push(row?.into_want(connection)?);
    }
    Ok(wants)
}

/// Adds one Part to the Want's Title, `skipped` outside its Scope. Under
/// [`Announced::Later`] the Scope's `future` decides.
pub fn add_part(
    connection: &Connection,
    want: &Want,
    metadata: &PartMetadata,
    announced: Announced,
    today: &str,
) -> Result<PartId, StoreError> {
    let part = Part {
        id: PartId::new(0),
        title_id: want.title.id,
        state: PartState::Skipped,
        season: metadata.season,
        number: metadata.number,
        name: metadata.name.clone(),
        release_dates: metadata.release_dates.clone(),
    };
    let state = want.scope.resolve(&part, announced, false, today);
    let dates = &part.release_dates;
    connection.execute(
        "INSERT INTO part (title_id, state, season, number, cinema, digital, physical, air, name)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        (
            want.title.id.get(),
            state.as_str(),
            part.season,
            part.number,
            &dates.cinema,
            &dates.digital,
            &dates.physical,
            &dates.air,
            &part.name,
        ),
    )?;
    Ok(PartId::new(connection.last_insert_rowid()))
}

/// Whether a change is only planned (rolled back, no Event) or applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Commit {
    Plan,
    Apply,
}

/// A film has one Part, so only `"all"` fits it.
fn check_scope(kind: Kind, scope: &Scope) -> Result<(), StoreError> {
    if kind == Kind::Film && scope.selection != Selection::All {
        return Err(StoreError::Conflict(
            "a film is one Part; its selection is \"all\"".into(),
        ));
    }
    Ok(())
}

/// What a Scope change did, or would do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rescoped {
    pub want: Want,
    pub unskipped: Vec<PartChange>,
    pub skipped: Vec<PartChange>,
}

/// Sets the Want's Scope and moves its Parts into or out of `skipped`; media files, Jobs
/// and history stay. Every Part counts as [`Announced::Before`] from now on.
pub fn rescope(
    connection: &mut Connection,
    bus: &EventBus,
    id: WantId,
    scope: Scope,
    today: &str,
    commit: Commit,
) -> Result<Rescoped, StoreError> {
    let transaction = connection.transaction()?;
    let want = get(&transaction, id)?;
    check_scope(want.title.kind, &scope)?;
    let (unskipped, skipped) = apply_scope(&transaction, want.title.id, &scope, today)?;
    transaction.execute(
        "UPDATE want SET scope = ?2 WHERE id = ?1",
        (id.get(), serde_json::to_string(&scope)?),
    )?;
    let want = get(&transaction, id)?;
    let rescoped = Rescoped {
        want,
        unskipped,
        skipped,
    };
    if commit == Commit::Plan {
        // Dropping the transaction rolls it back.
        return Ok(rescoped);
    }
    let event = event_log::append(
        &transaction,
        &Event::WantRescoped {
            want: rescoped.want.clone(),
            unskipped: rescoped.unskipped.clone(),
            skipped: rescoped.skipped.clone(),
        },
    )?;
    transaction.commit()?;
    bus.publish(event);
    Ok(rescoped)
}

/// Moves the Title's Parts into or out of `skipped` under `scope`, every Part counting as
/// [`Announced::Before`]. Returns the moves: unskipped, then skipped.
fn apply_scope(
    connection: &Connection,
    title_id: TitleId,
    scope: &Scope,
    today: &str,
) -> Result<(Vec<PartChange>, Vec<PartChange>), StoreError> {
    let (mut unskipped, mut skipped) = (Vec::new(), Vec::new());
    for part in parts(connection, title_id)? {
        let has_file = part.state == PartState::Skipped && has_file(connection, part.id)?;
        let to = scope.resolve(&part, Announced::Before, has_file, today);
        if to == part.state {
            continue;
        }
        set_part_state(connection, part.id, to)?;
        let change = PartChange { part, to };
        if to == PartState::Skipped {
            skipped.push(change);
        } else {
            unskipped.push(change);
        }
    }
    Ok((unskipped, skipped))
}

/// One Want not cancelled per Title, whatever its Library: Part state, Scope included, lives on the
/// Title, so a second Want would share the first one's skipped Parts and files. `asking`
/// is the Want being matched, if any.
fn refuse_held(
    connection: &Connection,
    title_id: TitleId,
    asking: Option<WantId>,
) -> Result<(), StoreError> {
    let held: Option<(i64, String, Kind)> = connection
        .query_row(
            "SELECT want.id, title.name, title.kind FROM want JOIN title ON title.id = want.title_id
             WHERE want.title_id = ?1 AND want.state IS NOT ?2 AND want.id IS NOT ?3
             ORDER BY want.id LIMIT 1",
            (
                title_id.get(),
                StoredWantState::Cancelled.as_str(),
                asking.map(WantId::get),
            ),
            |row| Ok((row.get(0)?, row.get(1)?, parsed(row, 2)?)),
        )
        .optional()?;
    let Some((id, name, kind)) = held else {
        return Ok(());
    };
    let instead = if !kind.is_show() {
        "cancel it first to want it again"
    } else {
        "change its Scope with want_rescope, or cancel it first"
    };
    Err(StoreError::Conflict(format!(
        "{name} is already wanted by want {id}: {instead}"
    )))
}

/// Pauses a matched Want: no Job starts for it and a running one waits. A pending Want has
/// nothing to pause, and resuming could not tell it from a matched one. Pausing twice
/// changes nothing.
pub fn pause(connection: &mut Connection, bus: &EventBus, id: WantId) -> Result<Want, StoreError> {
    let to = Some(StoredWantState::Paused);
    let event = |want| Event::WantPaused { want };
    set_stored(connection, bus, id, to, event, |state| match state {
        WantState::Paused => Ok(false),
        WantState::Pending | WantState::Cancelled => Err(format!(
            "want {id} is {state}; only a matched Want can be paused"
        )),
        _ => Ok(true),
    })
}

/// Lets a paused Want go on; its waiting Jobs carry on where they stopped.
pub fn resume(connection: &mut Connection, bus: &EventBus, id: WantId) -> Result<Want, StoreError> {
    let event = |want| Event::WantResumed { want };
    set_stored(connection, bus, id, None, event, |state| match state {
        WantState::Paused => Ok(true),
        WantState::Pending | WantState::Cancelled => {
            Err(format!("want {id} is {state}, not paused"))
        }
        _ => Ok(false),
    })
}

/// Withdraws a Want for good: no Job starts for it, the worker stops a running one, and
/// its files stay. Cancelling twice changes nothing.
pub fn cancel(connection: &mut Connection, bus: &EventBus, id: WantId) -> Result<Want, StoreError> {
    let to = Some(StoredWantState::Cancelled);
    let event = |want| Event::WantCancelled { want };
    set_stored(connection, bus, id, to, event, |state| {
        Ok(state != WantState::Cancelled)
    })
}

/// Writes `to` when `changes` says so; `Ok(false)` leaves the Want as it is and logs
/// nothing, an `Err` is a conflict.
fn set_stored(
    connection: &mut Connection,
    bus: &EventBus,
    id: WantId,
    to: Option<StoredWantState>,
    event: fn(Want) -> Event,
    changes: impl FnOnce(WantState) -> Result<bool, String>,
) -> Result<Want, StoreError> {
    let transaction = connection.transaction()?;
    let want = get(&transaction, id)?;
    if !changes(want.state).map_err(StoreError::Conflict)? {
        return Ok(want);
    }
    transaction.execute(
        "UPDATE want SET state = ?2 WHERE id = ?1",
        (id.get(), to.map(StoredWantState::as_str)),
    )?;
    let want = get(&transaction, id)?;
    let logged = event_log::append(&transaction, &event(want.clone()))?;
    transaction.commit()?;
    bus.publish(logged);
    Ok(want)
}

/// Reads the library area's `media_file` table, which the binary always migrates. Only
/// live rows count, as in `media_file::live`: a replaced row's file is gone.
fn has_file(connection: &Connection, id: PartId) -> Result<bool, StoreError> {
    Ok(connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM media_file WHERE part_id = ?1 AND replaced_by IS NULL
             AND gone_at IS NULL)",
        [id.get()],
        |row| row.get(0),
    )?)
}

/// SQLite's INTEGER is signed.
fn sql_id(id: Option<u64>) -> Result<Option<i64>, rusqlite::Error> {
    id.map(i64::try_from)
        .transpose()
        .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
}

pub fn get(connection: &Connection, id: WantId) -> Result<Want, StoreError> {
    let row = connection
        .query_row(
            &format!("{SELECT} WHERE want.id = ?1"),
            [id.get()],
            WantRow::read,
        )
        .optional()?
        .ok_or_else(|| StoreError::NotFound(format!("want {id}")))?;
    row.into_want(connection)
}

/// Oldest first.
pub fn list(connection: &Connection) -> Result<Vec<Want>, StoreError> {
    let mut statement = connection.prepare(&format!("{SELECT} ORDER BY want.id"))?;
    let rows = statement.query_map([], WantRow::read)?;
    let mut wants = Vec::new();
    for row in rows {
        wants.push(row?.into_want(connection)?);
    }
    Ok(wants)
}

/// The Title's Wants, oldest first.
pub fn of_title(connection: &Connection, title_id: TitleId) -> Result<Vec<Want>, StoreError> {
    let mut statement = connection.prepare(&format!(
        "{SELECT} WHERE want.title_id = ?1 ORDER BY want.id"
    ))?;
    let rows = statement.query_map([title_id.get()], WantRow::read)?;
    let mut wants = Vec::new();
    for row in rows {
        wants.push(row?.into_want(connection)?);
    }
    Ok(wants)
}

pub fn title(connection: &Connection, id: TitleId) -> Result<Title, StoreError> {
    connection
        .query_row(
            &format!("SELECT {TITLE_COLUMNS} FROM title WHERE title.id = ?1"),
            [id.get()],
            |row| read_title(row, 0),
        )
        .optional()?
        .ok_or_else(|| StoreError::NotFound(format!("title {id}")))
}

/// Which Titles `titles` returns.
#[derive(Debug, Clone, Default)]
pub struct TitleFilter {
    /// Empty: every Kind.
    pub kinds: Vec<Kind>,
    /// Part of the name, case aside.
    pub name: Option<String>,
    pub offset: u32,
    pub limit: u32,
}

/// A Title with counts of its Parts and Wants, as `title_list` shows it.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct TitleSummary {
    pub title: Title,
    /// Parts out and not `skipped`.
    pub parts_wanted: u32,
    /// Of those, the ones in the Library.
    pub parts_available: u32,
    /// Parts not out yet and not `skipped`; not in `parts_wanted`.
    pub parts_unreleased: u32,
    /// Of `parts_wanted`, the ones in `needs_help`.
    pub parts_needs_help: u32,
    /// Wants for it that are not cancelled; 0 for a Title only adopted from disk.
    pub want_count: u32,
    /// Its running Downloads, one each.
    pub downloads: Vec<DownloadProgress>,
}

/// One page of `title_list`.
#[derive(Debug)]
pub struct TitleListPage {
    pub titles: Vec<TitleSummary>,
    /// Titles matching the filter in all.
    pub total: u32,
    /// Of those, the ones with an `available` Part.
    pub available: u32,
}

/// A leading article does not count in the order, so The Godfather sorts under G, beside
/// the initials the UI draws for it.
const SORT_NAME: &str = "CASE
        WHEN title.name LIKE 'the %' THEN substr(title.name, 5)
        WHEN title.name LIKE 'an %' THEN substr(title.name, 4)
        WHEN title.name LIKE 'a %' THEN substr(title.name, 3)
        ELSE title.name
    END COLLATE NOCASE";

/// One page of Titles by name, and how many match the filter in all.
pub fn titles(connection: &Connection, filter: &TitleFilter) -> Result<TitleListPage, StoreError> {
    let kinds = if filter.kinds.is_empty() {
        None
    } else {
        Some(serde_json::to_string(&filter.kinds)?)
    };
    // LIKE ignores ASCII case only; good enough for a filter box.
    let name = filter.name.as_deref().map(|name| {
        let escaped = name
            .replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_");
        format!("%{escaped}%")
    });
    let condition = "(?1 IS NULL OR title.kind IN (SELECT value FROM json_each(?1)))
        AND (?2 IS NULL OR title.name LIKE ?2 ESCAPE '\\')";
    let (total, available): (u32, u32) = connection.query_row(
        &format!(
            "SELECT count(*), coalesce(sum(EXISTS (SELECT 1 FROM part
                 WHERE part.title_id = title.id AND part.state = ?3)), 0)
             FROM title WHERE {condition}"
        ),
        (
            kinds.as_deref(),
            name.as_deref(),
            PartState::Available.as_str(),
        ),
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let mut statement = connection.prepare(&format!(
        "SELECT {TITLE_COLUMNS},
             (SELECT count(*) FROM part WHERE part.title_id = title.id
                 AND part.state NOT IN (?3, ?8)),
             (SELECT count(*) FROM part WHERE part.title_id = title.id AND part.state = ?4),
             (SELECT count(*) FROM part WHERE part.title_id = title.id AND part.state = ?8),
             (SELECT count(*) FROM part WHERE part.title_id = title.id AND part.state = ?9),
             (SELECT count(*) FROM want WHERE want.title_id = title.id
                 AND want.state IS NOT ?7)
         FROM title WHERE {condition}
         ORDER BY {SORT_NAME}, title.year, title.id
         LIMIT ?5 OFFSET ?6"
    ))?;
    let rows = statement.query_map(
        (
            kinds.as_deref(),
            name.as_deref(),
            PartState::Skipped.as_str(),
            PartState::Available.as_str(),
            filter.limit,
            filter.offset,
            StoredWantState::Cancelled.as_str(),
            PartState::Unreleased.as_str(),
            PartState::NeedsHelp.as_str(),
        ),
        |row| {
            Ok(TitleSummary {
                title: read_title(row, 0)?,
                parts_wanted: row.get(9)?,
                parts_available: row.get(10)?,
                parts_unreleased: row.get(11)?,
                parts_needs_help: row.get(12)?,
                want_count: row.get(13)?,
                downloads: Vec::new(),
            })
        },
    )?;
    let mut titles = rows.collect::<Result<Vec<_>, rusqlite::Error>>()?;
    let ids: Vec<TitleId> = titles.iter().map(|summary| summary.title.id).collect();
    let mut downloads = downloads(connection, &ids)?;
    for summary in &mut titles {
        summary.downloads = downloads.remove(&summary.title.id).unwrap_or_default();
    }
    Ok(TitleListPage {
        titles,
        total,
        available,
    })
}

/// Wants no metadata source has matched yet, oldest first.
pub fn pending(connection: &Connection) -> Result<Vec<Want>, StoreError> {
    let mut statement =
        connection.prepare(&format!("{SELECT} WHERE want.state = ?1 ORDER BY want.id"))?;
    let rows = statement.query_map([StoredWantState::Pending.as_str()], WantRow::read)?;
    let mut wants = Vec::new();
    for row in rows {
        wants.push(row?.into_want(connection)?);
    }
    Ok(wants)
}

/// A Part of a Want, with the Want's Profile.
#[derive(Debug, Clone, PartialEq)]
pub struct WantedPart {
    pub want_id: WantId,
    pub profile_id: ProfileId,
    pub part: Part,
}

/// Every `missing` Part of a matched Want that is not paused or cancelled,
/// oldest Want first. A Part two Wants cover is listed once, under the older.
pub fn missing(connection: &Connection) -> Result<Vec<WantedPart>, StoreError> {
    wanted(connection, PartState::Missing)
}

/// Every `available` Part, listed as `missing` lists them: what an upgrade may replace.
pub fn available(connection: &Connection) -> Result<Vec<WantedPart>, StoreError> {
    wanted(connection, PartState::Available)
}

fn wanted(connection: &Connection, state: PartState) -> Result<Vec<WantedPart>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT want.id, want.profile_id, part.id, part.title_id, part.state, part.season,
             part.number, part.cinema, part.digital, part.physical, part.air, part.name
         FROM want JOIN part ON part.title_id = want.title_id
         WHERE want.state IS NULL AND part.state = ?1
         ORDER BY want.id, part.season, part.number, part.id",
    )?;
    let rows = statement.query_map([state.as_str()], |row| {
        let part = Part {
            id: PartId::new(row.get(2)?),
            title_id: TitleId::new(row.get(3)?),
            state: parsed(row, 4)?,
            season: row.get(5)?,
            number: row.get(6)?,
            name: row.get(11)?,
            release_dates: ReleaseDates {
                cinema: row.get(7)?,
                digital: row.get(8)?,
                physical: row.get(9)?,
                air: row.get(10)?,
            },
        };
        let profile_id = ProfileId::new(row.get::<_, String>(1)?);
        Ok((WantId::new(row.get(0)?), profile_id, part))
    })?;
    let mut seen = HashSet::new();
    let mut wanted = Vec::new();
    for row in rows {
        let (want_id, profile_id, part) = row?;
        if seen.insert(part.id) {
            wanted.push(WantedPart {
                want_id,
                profile_id,
                part,
            });
        }
    }
    Ok(wanted)
}

/// Every Part of the Title, in scope or not.
pub fn parts(connection: &Connection, title_id: TitleId) -> Result<Vec<Part>, StoreError> {
    let mut statement = connection.prepare(&format!(
        "{PART_SELECT} WHERE title_id = ?1 ORDER BY season, number, id"
    ))?;
    let rows = statement.query_map([title_id.get()], read_part)?;
    Ok(rows.collect::<Result<Vec<Part>, rusqlite::Error>>()?)
}

pub fn part(connection: &Connection, id: PartId) -> Result<Part, StoreError> {
    connection
        .query_row(
            &format!("{PART_SELECT} WHERE id = ?1"),
            [id.get()],
            read_part,
        )
        .optional()?
        .ok_or_else(|| StoreError::NotFound(format!("part {id}")))
}

/// The film Title with this year and a name that compares equal, or a new one; `true` when
/// it was created.
pub fn film_title(
    connection: &Connection,
    name: &str,
    year: u16,
) -> Result<(TitleId, bool), StoreError> {
    let named = Named {
        kind: Kind::Film,
        name,
        year: Some(year),
        ids: &ExternalIds::default(),
    };
    match find_title(connection, &named, None)? {
        Some(id) => Ok((id, false)),
        None => Ok((insert_title(connection, &named)?, true)),
    }
}

/// A Title as a person, a scan or a metadata source names it, before it has a row.
struct Named<'a> {
    kind: Kind,
    name: &'a str,
    year: Option<u16>,
    ids: &'a ExternalIds,
}

/// Whether `existing` is the Title `named` names. An external id both sides carry decides
/// alone, so a translated or retitled name still matches; otherwise the year must agree
/// (remakes) and the names compare equal. Show Kinds count as one, since a scan can only
/// guess which a show is; a show's year counts only when both sides have one, since
/// Sonarr's default folder name has none.
fn is_same(existing: &Title, named: &Named<'_>) -> bool {
    if existing.kind.is_show() != named.kind.is_show() {
        return false;
    }
    if let (Some(a), Some(b)) = (existing.ids.tmdb_id, named.ids.tmdb_id) {
        return a == b;
    }
    if let (Some(a), Some(b)) = (&existing.ids.imdb_id, &named.ids.imdb_id) {
        return a == b;
    }
    if let (Some(a), Some(b)) = (existing.ids.tvdb_id, named.ids.tvdb_id) {
        return a == b;
    }
    let wanted = comparable(named.name);
    // A name with no letters or digits would match every other such name.
    let years = existing.year == named.year
        || (named.kind.is_show() && (existing.year.is_none() || named.year.is_none()));
    !wanted.is_empty() && years && comparable(&existing.name) == wanted
}

/// The oldest Title [`is_same`] as `named`, other than `except`.
fn find_title(
    connection: &Connection,
    named: &Named<'_>,
    except: Option<TitleId>,
) -> Result<Option<TitleId>, StoreError> {
    let ids = named.ids;
    let by_id = ids.tmdb_id.is_some() || ids.imdb_id.is_some() || ids.tvdb_id.is_some();
    let show = named.kind.is_show();
    // Without an id only a Title of the same year can match: skip reading the others.
    let mut statement = connection.prepare(
        "SELECT id, kind, name, year, tmdb_id, imdb_id, tvdb_id, poster, aliases FROM title
         WHERE (kind = ?1 OR (?5 AND kind != 'film'))
         AND (?2 OR year IS ?3 OR (?5 AND (year IS NULL OR ?3 IS NULL)))
         AND id IS NOT ?4
         ORDER BY id",
    )?;
    let rows = statement.query_map(
        (
            named.kind.as_str(),
            by_id,
            named.year,
            except.map(TitleId::get),
            show,
        ),
        |row| read_title(row, 0),
    )?;
    for row in rows {
        let title = row?;
        if is_same(&title, named) {
            return Ok(Some(title.id));
        }
    }
    Ok(None)
}

fn insert_title(connection: &Connection, named: &Named<'_>) -> Result<TitleId, StoreError> {
    connection.execute(
        "INSERT INTO title (kind, name, year, tmdb_id, imdb_id, tvdb_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        (
            named.kind.as_str(),
            named.name,
            named.year,
            sql_id(named.ids.tmdb_id)?,
            &named.ids.imdb_id,
            sql_id(named.ids.tvdb_id)?,
        ),
    )?;
    Ok(TitleId::new(connection.last_insert_rowid()))
}

/// Keeps the ids a Title has; fills only those it lacks.
fn set_missing_ids(
    connection: &Connection,
    id: TitleId,
    ids: &ExternalIds,
) -> Result<(), StoreError> {
    connection.execute(
        "UPDATE title SET tmdb_id = COALESCE(tmdb_id, ?2), imdb_id = COALESCE(imdb_id, ?3),
         tvdb_id = COALESCE(tvdb_id, ?4) WHERE id = ?1",
        (
            id.get(),
            sql_id(ids.tmdb_id)?,
            &ids.imdb_id,
            sql_id(ids.tvdb_id)?,
        ),
    )?;
    Ok(())
}

/// A film's one Part, with no season or number; created `missing` if the Title has none.
pub fn film_part(connection: &Connection, title_id: TitleId) -> Result<PartId, StoreError> {
    let existing: Option<i64> = connection
        .query_row(
            "SELECT id FROM part WHERE title_id = ?1 AND season IS NULL ORDER BY id LIMIT 1",
            [title_id.get()],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(id) = existing {
        return Ok(PartId::new(id));
    }
    connection.execute(
        "INSERT INTO part (title_id, state) VALUES (?1, ?2)",
        (title_id.get(), PartState::Missing.as_str()),
    )?;
    Ok(PartId::new(connection.last_insert_rowid()))
}

/// The show Title with a name that compares equal and no other year, or a new one of
/// `kind`; `true` when it was created. A matched Title counts: its new episodes are adopted
/// into it.
pub fn show_title(
    connection: &Connection,
    kind: Kind,
    name: &str,
    year: Option<u16>,
) -> Result<(TitleId, bool), StoreError> {
    let named = Named {
        kind,
        name,
        year,
        ids: &ExternalIds::default(),
    };
    match find_title(connection, &named, None)? {
        Some(id) => Ok((id, false)),
        None => Ok((insert_title(connection, &named)?, true)),
    }
}

/// The show's Part the file names; created `missing` if the Title has none. A Part known
/// only by air date or Absolute number is seasonless until a match gives it the metadata's
/// season and number; until then an absolute one holds its Absolute number in `number`.
pub fn show_part(
    connection: &Connection,
    title_id: TitleId,
    numbering: &FileNumbering,
) -> Result<PartId, StoreError> {
    let title = title_id.get();
    let existing: Option<i64> = match numbering {
        FileNumbering::Numbered(at) => connection
            .query_row(
                "SELECT id FROM part WHERE title_id = ?1 AND season = ?2 AND number = ?3",
                (title, at.season, at.number),
                |row| row.get(0),
            )
            .optional()?,
        FileNumbering::Aired(date) => connection
            .query_row(
                "SELECT id FROM part WHERE title_id = ?1 AND air = ?2
                 ORDER BY season IS NULL, id LIMIT 1",
                (title, date),
                |row| row.get(0),
            )
            .optional()?,
        // Counting is only sound once a match has brought every Part; before that, the
        // seasonless Part holding the number.
        FileNumbering::Absolute(absolute) => {
            let matched: bool = connection.query_row(
                "SELECT tmdb_id IS NOT NULL FROM title WHERE id = ?1",
                [title],
                |row| row.get(0),
            )?;
            let all = parts(connection, title_id)?;
            let found = if matched {
                AbsoluteNumbers::new(all.iter().map(|p| (p.season, p.number)))
                    .part_number(*absolute)
                    .and_then(|at| {
                        all.iter()
                            .find(|p| (p.season, p.number) == (Some(at.season), Some(at.number)))
                    })
            } else {
                None
            };
            found
                .or_else(|| {
                    all.iter()
                        .find(|p| p.season.is_none() && p.number == Some(*absolute))
                })
                .map(|p| p.id.get())
        }
    };
    if let Some(id) = existing {
        return Ok(PartId::new(id));
    }
    let (season, number, air) = match numbering {
        FileNumbering::Numbered(at) => (Some(at.season), Some(at.number), None),
        FileNumbering::Aired(date) => (None, None, Some(date.as_str())),
        FileNumbering::Absolute(absolute) => (None, Some(*absolute), None),
    };
    connection.execute(
        "INSERT INTO part (title_id, state, season, number, air) VALUES (?1, ?2, ?3, ?4, ?5)",
        (title, PartState::Missing.as_str(), season, number, air),
    )?;
    Ok(PartId::new(connection.last_insert_rowid()))
}

/// Show Kinds are one to a scan; the Want's or the match's Kind is the real one.
fn set_kind(connection: &Connection, id: TitleId, kind: Kind) -> Result<(), StoreError> {
    connection.execute(
        "UPDATE title SET kind = ?2 WHERE id = ?1",
        (id.get(), kind.as_str()),
    )?;
    Ok(())
}

/// A Part leaving `downloading` forgets its Download progress.
pub fn set_part_state(
    connection: &Connection,
    id: PartId,
    state: PartState,
) -> Result<(), StoreError> {
    connection.execute(
        "UPDATE part SET state = ?2, download = CASE WHEN ?2 = ?3 THEN download END
         WHERE id = ?1",
        (id.get(), state.as_str(), PartState::Downloading.as_str()),
    )?;
    Ok(())
}

/// Keeps the progress on each of its Parts still `downloading`.
pub fn set_download(
    connection: &Connection,
    progress: &DownloadProgress,
) -> Result<(), StoreError> {
    let ids: Vec<i64> = progress.part_ids.iter().map(|id| id.get()).collect();
    connection.execute(
        "UPDATE part SET download = ?2
         WHERE id IN (SELECT value FROM json_each(?1)) AND state = ?3",
        (
            serde_json::to_string(&ids)?,
            serde_json::to_string(progress)?,
            PartState::Downloading.as_str(),
        ),
    )?;
    Ok(())
}

/// The Download progress of each Title's Parts, one per Download.
pub fn downloads(
    connection: &Connection,
    title_ids: &[TitleId],
) -> Result<HashMap<TitleId, Vec<DownloadProgress>>, StoreError> {
    let ids: Vec<i64> = title_ids.iter().map(|id| id.get()).collect();
    let mut statement = connection.prepare(
        "SELECT DISTINCT title_id, download FROM part
         WHERE download IS NOT NULL AND title_id IN (SELECT value FROM json_each(?1))
         ORDER BY title_id, download",
    )?;
    let rows = statement.query_map([serde_json::to_string(&ids)?], |row| {
        let text: String = row.get(1)?;
        let progress: DownloadProgress = serde_json::from_str(&text).map_err(|e| invalid(1, e))?;
        Ok((TitleId::new(row.get(0)?), progress))
    })?;
    let mut downloads: HashMap<TitleId, Vec<DownloadProgress>> = HashMap::new();
    for row in rows {
        let (title_id, progress) = row?;
        let of_title = downloads.entry(title_id).or_default();
        // Parts written apart can differ by a poll; Jobs sharing a Download each name their own Parts.
        match of_title
            .iter_mut()
            .find(|known| known.client_download_id == progress.client_download_id)
        {
            Some(known) => {
                known.part_ids.extend(progress.part_ids);
                known.part_ids.sort_unstable();
                known.part_ids.dedup();
            }
            None => of_title.push(progress),
        }
    }
    Ok(downloads)
}

/// The progress of the Download these Parts are in, if one is running.
pub fn download_of(
    connection: &Connection,
    part_ids: &[PartId],
) -> Result<Option<DownloadProgress>, StoreError> {
    let ids: Vec<i64> = part_ids.iter().map(|id| id.get()).collect();
    let text: Option<String> = connection
        .query_row(
            "SELECT download FROM part
             WHERE download IS NOT NULL AND id IN (SELECT value FROM json_each(?1))
             ORDER BY id LIMIT 1",
            [serde_json::to_string(&ids)?],
            |row| row.get(0),
        )
        .optional()?;
    Ok(text.map(|text| serde_json::from_str(&text)).transpose()?)
}

/// Names each Part after the metadata, matched by season and number.
fn set_part_names(
    connection: &Connection,
    title_id: TitleId,
    parts: &[PartMetadata],
) -> Result<(), StoreError> {
    for part in parts {
        connection.execute(
            "UPDATE part SET name = ?4
             WHERE title_id = ?1 AND season IS ?2 AND number IS ?3 AND name IS NOT ?4",
            (title_id.get(), part.season, part.number, &part.name),
        )?;
    }
    Ok(())
}

/// Moves every `unreleased` Part that is out on `today` to `missing`, and returns them.
pub fn mark_out(connection: &mut Connection, today: &str) -> Result<Vec<PartId>, StoreError> {
    let transaction = connection.transaction()?;
    let unreleased = {
        let mut statement = transaction.prepare(&format!("{PART_SELECT} WHERE state = ?1"))?;
        let rows = statement.query_map([PartState::Unreleased.as_str()], read_part)?;
        rows.collect::<Result<Vec<Part>, rusqlite::Error>>()?
    };
    let mut out = Vec::new();
    for part in unreleased {
        if part.release_dates.is_out(today) {
            set_part_state(&transaction, part.id, PartState::Missing)?;
            out.push(part.id);
        }
    }
    transaction.commit()?;
    Ok(out)
}

const PART_SELECT: &str =
    "SELECT id, title_id, state, season, number, cinema, digital, physical, air, name FROM part";

fn read_part(row: &Row<'_>) -> rusqlite::Result<Part> {
    Ok(Part {
        id: PartId::new(row.get(0)?),
        title_id: TitleId::new(row.get(1)?),
        state: parsed(row, 2)?,
        season: row.get(3)?,
        number: row.get(4)?,
        name: row.get(9)?,
        release_dates: ReleaseDates {
            cinema: row.get(5)?,
            digital: row.get(6)?,
            physical: row.get(7)?,
            air: row.get(8)?,
        },
    })
}

/// The nine `TITLE_COLUMNS` from `first` on.
fn read_title(row: &Row<'_>, first: usize) -> rusqlite::Result<Title> {
    Ok(Title {
        id: TitleId::new(row.get(first)?),
        kind: parsed(row, first + 1)?,
        name: row.get(first + 2)?,
        year: row.get(first + 3)?,
        ids: ExternalIds {
            tmdb_id: row
                .get::<_, Option<i64>>(first + 4)?
                .map(u64::try_from)
                .transpose()
                .map_err(|e| invalid(first + 4, e))?,
            imdb_id: row.get(first + 5)?,
            tvdb_id: row
                .get::<_, Option<i64>>(first + 6)?
                .map(u64::try_from)
                .transpose()
                .map_err(|e| invalid(first + 6, e))?,
        },
        poster: row.get(first + 7)?,
        aliases: row
            .get::<_, Option<String>>(first + 8)?
            .map(|text| serde_json::from_str(&text))
            .transpose()
            .map_err(|e| invalid(first + 8, e))?
            .unwrap_or_default(),
    })
}

/// `NULL` for none, as on a Title never matched.
fn aliases_json(aliases: &[String]) -> Result<Option<String>, StoreError> {
    if aliases.is_empty() {
        return Ok(None);
    }
    Ok(Some(serde_json::to_string(aliases)?))
}

const TITLE_COLUMNS: &str =
    "title.id, title.kind, title.name, title.year, title.tmdb_id, title.imdb_id, title.tvdb_id,
     title.poster, title.aliases";

const SELECT: &str = "SELECT want.id, want.scope, want.profile_id, want.library_id, want.state,
        want.added_at, title.id, title.kind, title.name, title.year, title.tmdb_id,
        title.imdb_id, title.tvdb_id, title.poster, title.aliases
    FROM want JOIN title ON title.id = want.title_id";

/// A `want` row before its state is derived from the Parts.
struct WantRow {
    id: WantId,
    scope: Scope,
    profile_id: ProfileId,
    library_id: LibraryId,
    stored: Option<StoredWantState>,
    added_at: String,
    title: Title,
}

impl WantRow {
    fn read(row: &Row<'_>) -> rusqlite::Result<Self> {
        let scope: String = row.get(1)?;
        let stored: Option<String> = row.get(4)?;
        Ok(Self {
            id: WantId::new(row.get(0)?),
            scope: serde_json::from_str(&scope).map_err(|e| invalid(1, e))?,
            profile_id: ProfileId::new(row.get::<_, String>(2)?),
            library_id: LibraryId::new(row.get::<_, String>(3)?),
            stored: stored
                .map(|text| text.parse::<StoredWantState>())
                .transpose()
                .map_err(|e| invalid(4, e))?,
            added_at: row.get(5)?,
            title: read_title(row, 6)?,
        })
    }

    fn into_want(self, connection: &Connection) -> Result<Want, StoreError> {
        let state = match self.stored {
            Some(stored) => stored.into(),
            None => {
                let parts = parts(connection, self.title.id)?;
                WantState::derive(None, parts.iter().map(|part| part.state))
            }
        };
        Ok(Want {
            id: self.id,
            title: self.title,
            scope: self.scope,
            profile_id: self.profile_id,
            library_id: self.library_id,
            state,
            added_at: self.added_at,
        })
    }
}

fn parsed<T>(row: &Row<'_>, index: usize) -> rusqlite::Result<T>
where
    T: FromStr,
    T::Err: std::error::Error + Send + Sync + 'static,
{
    let text: String = row.get(index)?;
    text.parse().map_err(|e| invalid(index, e))
}

fn invalid(index: usize, error: impl std::error::Error + Send + Sync + 'static) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(index, Type::Text, Box::new(error))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use bowerbird_core::PartNumber;

    use super::*;
    use crate::{Store, StoreSettings};

    fn temp_path(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("bowerbird-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join("bowerbird.db")
    }

    fn input() -> NewWant {
        NewWant {
            kind: Kind::Film,
            name: "Dune".into(),
            year: Some(2021),
            ids: ExternalIds::default(),
            scope: Scope::default(),
            profile_id: ProfileId::new("hd"),
            library_id: LibraryId::new("films"),
        }
    }

    #[tokio::test]
    async fn wants_and_events_survive_a_restart() {
        let path = temp_path("restart");
        let settings = StoreSettings { path: path.clone() };
        let added = Store::new(settings.clone(), &[])
            .call(|connection| add(connection, &EventBus::default(), input()))
            .await
            .unwrap();
        assert_eq!(added.state, WantState::Pending);
        assert_eq!(added.title.kind, Kind::Film);

        let store = Store::new(settings, &[]);
        let wants = store.call(|connection| list(connection)).await.unwrap();
        assert_eq!(wants, vec![added.clone()]);
        let (name, payload): (String, String) = store
            .call(|connection| {
                Ok(
                    connection.query_row("SELECT name, payload FROM event", [], |row| {
                        Ok((row.get(0)?, row.get(1)?))
                    })?,
                )
            })
            .await
            .unwrap();
        assert_eq!(name, "want_added");
        let event: Event = serde_json::from_str(&payload).unwrap();
        assert_eq!(event, Event::WantAdded { want: added });

        let tampered = store
            .call(|connection| Ok(connection.execute("DELETE FROM event", [])?))
            .await;
        assert!(tampered.is_err(), "the event log accepted a delete");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[tokio::test]
    async fn titles_filter_page_and_count() {
        let path = temp_path("titles");
        let store = Store::new(StoreSettings { path: path.clone() }, &[]);
        let (page, article, shows, literal) = store
            .call(|connection| {
                for (kind, name) in [
                    (Kind::Film, "Alien"),
                    (Kind::Film, "Aliens"),
                    (Kind::Series, "Alien: Earth"),
                    (Kind::Film, "100%_Wolf"),
                    (Kind::Series, "The Alienist"),
                ] {
                    connection.execute(
                        "INSERT INTO title (kind, name) VALUES (?1, ?2)",
                        (kind.as_str(), name),
                    )?;
                }
                connection.execute(
                    "INSERT INTO part (title_id, state) VALUES (1, 'available'), (3, 'skipped'),
                     (3, 'missing'), (3, 'needs_help'), (3, 'needs_help'), (3, 'unreleased')",
                    [],
                )?;
                connection.execute(
                    "INSERT INTO want (title_id, scope, profile_id, library_id, state)
                     VALUES (3, '{}', 'p', 'l', NULL), (3, '{}', 'p', 'l', 'cancelled')",
                    [],
                )?;
                let filter = |kinds: Vec<Kind>, name: &str, offset| TitleFilter {
                    kinds,
                    name: Some(name.to_owned()),
                    offset,
                    limit: 1,
                };
                let page = titles(connection, &filter(vec![], "ALIEN", 1))?;
                let article = titles(connection, &filter(vec![], "alien", 2))?;
                let shows = titles(connection, &filter(vec![Kind::Series], "alien", 0))?;
                let literal = titles(connection, &filter(vec![], "%_", 0))?;
                Ok((page, article, shows, literal))
            })
            .await
            .unwrap();
        assert_eq!(page.total, 4, "case aside, every Kind");
        assert_eq!(page.available, 1, "only Alien has an available Part");
        assert_eq!(page.titles[0].title.name, "Alien: Earth", "second by name");
        assert_eq!(
            article.titles[0].title.name, "The Alienist",
            "sorts as Alienist, before Aliens"
        );
        let show = &shows.titles[0];
        assert_eq!(
            (
                show.parts_wanted,
                show.parts_available,
                show.parts_unreleased,
                show.parts_needs_help,
                show.want_count,
            ),
            (3, 0, 1, 2, 1),
            "wanted, available, unreleased, needs help, Wants not cancelled"
        );
        assert_eq!(
            literal.titles[0].title.name, "100%_Wolf",
            "% and _ match themselves"
        );
        assert_eq!(literal.titles.len(), 1);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn same_title_by_id_else_by_name_and_year() {
        let ids = |tmdb_id, imdb_id: Option<&str>| ExternalIds {
            tmdb_id,
            imdb_id: imdb_id.map(Into::into),
            tvdb_id: None,
        };
        let existing = |name: &str, year, ids| Title {
            id: TitleId::new(1),
            kind: Kind::Film,
            name: name.into(),
            year,
            ids,
            poster: None,
            aliases: Vec::new(),
        };
        let named = |name, year, ids| Named {
            kind: Kind::Film,
            name,
            year,
            ids,
        };
        let none = ids(None, None);
        let adopted = existing("Spider-Man - No Way Home", Some(2021), none.clone());
        assert!(is_same(
            &adopted,
            &named("Spider Man: No Way Home", Some(2021), &none)
        ));
        assert!(!is_same(&adopted, &named("Spider-Man", Some(2021), &none)));
        assert!(
            !is_same(&adopted, &named("Spider-Man - No Way Home", None, &none)),
            "remakes"
        );
        let dune = ids(Some(438631), None);
        assert!(
            is_same(
                &existing("Dune", Some(2021), none.clone()),
                &named("Dune", Some(2021), &dune)
            ),
            "an id only one side has is no evidence"
        );
        let matched = existing("Dune: Part One", Some(2021), dune.clone());
        assert!(
            is_same(&matched, &named("Duna", Some(2022), &dune)),
            "the id decides"
        );
        let other = ids(Some(1), None);
        assert!(!is_same(&matched, &named("Dune", Some(2021), &other)));
        let imdb = existing("Dune", Some(2021), ids(None, Some("tt1160419")));
        let other = ids(None, Some("tt0087182"));
        assert!(!is_same(&imdb, &named("Dune", Some(2021), &other)));
        let mut show = existing("Dune", Some(2021), none.clone());
        show.kind = Kind::Series;
        assert!(!is_same(&show, &named("Dune", Some(2021), &none)));
        let anime = |name, year| Named {
            kind: Kind::Anime,
            name,
            year,
            ids: &none,
        };
        assert!(is_same(&show, &anime("Dune", None)), "show Kinds are one");
        show.year = None;
        assert!(
            is_same(&show, &anime("Dune", Some(2021))),
            "a folder without a year"
        );
        assert!(!is_same(&show, &anime("Dune Prophecy", Some(2024))));
        assert!(!is_same(
            &existing("!!", None, none.clone()),
            &named("?", None, &none)
        ));
    }

    #[tokio::test]
    async fn a_want_reuses_the_title_a_scan_adopted() {
        let path = temp_path("reuse");
        let store = Store::new(StoreSettings { path: path.clone() }, &[]);
        store
            .call(|connection| {
                let bus = EventBus::default();
                let (adopted, created) = film_title(connection, "Dune", 2021)?;
                assert!(created);
                let part = film_part(connection, adopted)?;
                set_part_state(connection, part, PartState::Available)?;

                let want = add(connection, &bus, input())?;
                assert_eq!(want.title.id, adopted, "same name and year");
                cancel(connection, &bus, want.id)?;

                // Without a year only the match can tell, and the Want moves then.
                let mut undated = input();
                undated.year = None;
                let undated = add(connection, &bus, undated)?;
                assert_ne!(undated.title.id, adopted);
                let metadata = TitleMetadata {
                    kind: Kind::Film,
                    status: None,
                    name: "Dune".into(),
                    year: Some(2021),
                    ids: ExternalIds {
                        tmdb_id: Some(438631),
                        ..ExternalIds::default()
                    },
                    parts: vec![PartMetadata {
                        season: None,
                        number: None,
                        name: None,
                        release_dates: ReleaseDates::default(),
                    }],
                    poster: None,
                    aliases: Vec::new(),
                };
                let matched = match_title(connection, &bus, undated.id, &metadata, "2026-12-11")?;
                assert_eq!(matched.title.id, adopted);
                assert_eq!(matched.state, WantState::Fulfilled, "the film is on disk");
                assert_eq!(parts(connection, adopted)?.len(), 1, "no second Part");
                let dropped: i64 = connection.query_row(
                    "SELECT count(*) FROM title WHERE id = ?1",
                    [undated.title.id.get()],
                    |row| row.get(0),
                )?;
                assert_eq!(dropped, 0, "the empty Title is gone");
                Ok(())
            })
            .await
            .unwrap();
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[tokio::test]
    async fn state_is_derived_from_parts_in_scope() {
        let path = temp_path("derive");
        let store = Store::new(StoreSettings { path: path.clone() }, &[]);
        let want = store
            .call(|connection| {
                let want = add(connection, &EventBus::default(), input())?;
                connection.execute(
                    "UPDATE want SET state = NULL WHERE id = ?1",
                    [want.id.get()],
                )?;
                connection.execute(
                    "INSERT INTO part (title_id, state, season, number) VALUES
                     (?1, 'available', 1, 1), (?1, 'skipped', 2, 1)",
                    [want.title.id.get()],
                )?;
                get(connection, want.id)
            })
            .await
            .unwrap();
        assert_eq!(want.state, WantState::Fulfilled, "season 2 is skipped");
        let missing = store
            .call(|connection| get(connection, WantId::new(99)))
            .await;
        assert!(
            matches!(missing, Err(StoreError::NotFound(_))),
            "{missing:?}"
        );
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[tokio::test]
    async fn pause_resume_cancel() {
        let path = temp_path("set-stored");
        let store = Store::new(StoreSettings { path: path.clone() }, &[]);
        store
            .call(|connection| {
                let bus = EventBus::default();
                let id = add(connection, &bus, input())?.id;
                assert!(matches!(
                    pause(connection, &bus, id),
                    Err(StoreError::Conflict(_))
                ));
                connection.execute("UPDATE want SET state = NULL WHERE id = ?1", [id.get()])?;
                assert_eq!(resume(connection, &bus, id)?.state, WantState::Waiting);
                assert_eq!(pause(connection, &bus, id)?.state, WantState::Paused);
                assert_eq!(pause(connection, &bus, id)?.state, WantState::Paused);
                assert_eq!(resume(connection, &bus, id)?.state, WantState::Waiting);
                assert_eq!(cancel(connection, &bus, id)?.state, WantState::Cancelled);
                assert_eq!(cancel(connection, &bus, id)?.state, WantState::Cancelled);
                assert!(matches!(
                    resume(connection, &bus, id),
                    Err(StoreError::Conflict(_))
                ));
                let logged: i64 = connection.query_row(
                    "SELECT count(*) FROM event WHERE name IN
                     ('want_paused', 'want_resumed', 'want_cancelled')",
                    [],
                    |row| row.get(0),
                )?;
                assert_eq!(logged, 3, "a repeat logs nothing");
                Ok(())
            })
            .await
            .unwrap();
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    fn show_metadata() -> TitleMetadata {
        let episode = |season, number, digital: &str| PartMetadata {
            season: Some(season),
            number: Some(number),
            name: None,
            release_dates: ReleaseDates {
                digital: Some(digital.into()),
                ..ReleaseDates::default()
            },
        };
        TitleMetadata {
            kind: Kind::Series,
            status: None,
            name: "Severance".into(),
            year: Some(2022),
            ids: ExternalIds::default(),
            parts: vec![
                episode(1, 1, "2022-02-18"),
                episode(1, 2, "2022-02-18"),
                episode(2, 1, "2025-01-17"),
                episode(3, 1, "2099-01-01"),
            ],
            poster: None,
            aliases: Vec::new(),
        }
    }

    fn states(connection: &Connection, title_id: TitleId) -> Vec<(u32, u32, PartState)> {
        let parts = parts(connection, title_id).unwrap();
        let rows = parts.iter().map(|p| {
            let (season, number) = (p.season.unwrap(), p.number.unwrap());
            (season, number, p.state)
        });
        rows.collect()
    }

    fn chosen(seasons: &[u32], parts: &[(u32, u32)], future: bool) -> Scope {
        Scope {
            selection: Selection::Chosen {
                seasons: seasons.iter().copied().collect(),
                parts: parts
                    .iter()
                    .map(|&(season, number)| PartNumber { season, number })
                    .collect(),
            },
            future,
        }
    }

    /// The library area's table, which `has_file` reads.
    fn media_file_table(connection: &Connection) -> rusqlite::Result<()> {
        connection.execute_batch(
            "CREATE TABLE media_file (id INTEGER PRIMARY KEY, part_id INTEGER,
                 replaced_by INTEGER, gone_at TEXT)",
        )
    }

    #[tokio::test]
    async fn a_show_wanted_again_reuses_its_title_and_files() {
        use PartState::{Available, Missing, Skipped, Unreleased};
        const TODAY: &str = "2026-12-11";
        let path = temp_path("show-again");
        let store = Store::new(StoreSettings { path: path.clone() }, &[]);
        store
            .call(|connection| {
                media_file_table(connection)?;
                let bus = EventBus::default();
                let show = |scope| NewWant {
                    kind: Kind::Series,
                    name: "Severance".into(),
                    year: Some(2022),
                    scope,
                    ..input()
                };
                let first = add(connection, &bus, show(chosen(&[2], &[], false)))?;
                let first = match_title(connection, &bus, first.id, &show_metadata(), TODAY)?;
                let title = first.title.id;
                let s2e1 = parts(connection, title)?[2].id;
                set_part_state(connection, s2e1, Available)?;
                connection.execute("INSERT INTO media_file (part_id) VALUES (?1)", [s2e1.get()])?;

                let refused = add(connection, &bus, show(Scope::default()));
                assert!(
                    matches!(&refused, Err(StoreError::Conflict(m)) if m.contains("want_rescope")),
                    "a second Want not cancelled: {refused:?}"
                );
                let mut film = add(connection, &bus, input())?;
                film = match_title(connection, &bus, film.id, &film_metadata(), TODAY)?;
                assert!(
                    matches!(add(connection, &bus, input()), Err(StoreError::Conflict(_))),
                    "films alike"
                );
                cancel(connection, &bus, film.id)?;
                assert_eq!(add(connection, &bus, input())?.title.id, film.title.id);

                cancel(connection, &bus, first.id)?;
                let again = add(connection, &bus, show(Scope::default()))?;
                assert_eq!(again.title.id, title, "the cancelled Want's Title");
                let again = match_title(connection, &bus, again.id, &show_metadata(), TODAY)?;
                assert_eq!(
                    states(connection, title),
                    [
                        (1, 1, Missing),
                        (1, 2, Missing),
                        (2, 1, Available),
                        (3, 1, Unreleased)
                    ],
                    "the first Want's skipped Parts take this Scope; the file stays"
                );
                assert_eq!(again.state, WantState::Active);

                // Same show, named so only the match can tell.
                let typo = NewWant {
                    name: "Severence".into(),
                    ..show(chosen(&[1], &[], false))
                };
                let typo = add(connection, &bus, typo)?;
                assert_ne!(typo.title.id, title);
                let refused = match_title(connection, &bus, typo.id, &show_metadata(), TODAY);
                assert!(
                    matches!(refused, Err(StoreError::Conflict(_))),
                    "{refused:?}"
                );
                assert_eq!(get(connection, typo.id)?.state, WantState::Pending);
                assert!(states(connection, title).iter().all(|p| p.2 != Skipped));
                Ok(())
            })
            .await
            .unwrap();
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    fn film_metadata() -> TitleMetadata {
        TitleMetadata {
            kind: Kind::Film,
            status: None,
            name: "Dune".into(),
            aliases: Vec::new(),
            year: Some(2021),
            ids: ExternalIds::default(),
            parts: vec![PartMetadata {
                season: None,
                number: None,
                name: None,
                release_dates: ReleaseDates::default(),
            }],
            poster: None,
        }
    }

    #[tokio::test]
    async fn a_scope_narrows_and_widens_without_losing_files() {
        use PartState::{Available, Missing, Skipped, Unreleased};
        const TODAY: &str = "2026-12-11";
        let path = temp_path("scope");
        let store = Store::new(StoreSettings { path: path.clone() }, &[]);
        store
            .call(|connection| {
                // The library area's table, which rescope reads.
                media_file_table(connection)?;
                let bus = EventBus::default();
                let mut new = input();
                new.kind = Kind::Series;
                new.scope = chosen(&[2], &[], false);
                let want = add(connection, &bus, new)?;
                let want = match_title(connection, &bus, want.id, &show_metadata(), TODAY)?;
                let title = want.title.id;
                assert_eq!(
                    states(connection, title),
                    [
                        (1, 1, Skipped),
                        (1, 2, Skipped),
                        (2, 1, Missing),
                        (3, 1, Skipped)
                    ],
                    "matched under the Scope"
                );

                let narrow = chosen(&[2, 3], &[(1, 2)], false);
                let plan = rescope(
                    connection,
                    &bus,
                    want.id,
                    narrow.clone(),
                    TODAY,
                    Commit::Plan,
                )?;
                assert_eq!(plan.want.scope, narrow);
                let moved: Vec<_> = plan.unskipped.iter().map(|c| c.to).collect();
                assert_eq!(moved, [Missing, Unreleased]);
                assert!(plan.skipped.is_empty());
                assert_eq!(get(connection, want.id)?.scope, chosen(&[2], &[], false));
                assert_eq!(states(connection, title)[1].2, Skipped, "a plan rolls back");

                rescope(connection, &bus, want.id, narrow, TODAY, Commit::Apply)?;
                assert_eq!(
                    states(connection, title),
                    [
                        (1, 1, Skipped),
                        (1, 2, Missing),
                        (2, 1, Missing),
                        (3, 1, Unreleased)
                    ]
                );

                let s2e1 = parts(connection, title)?[2].id;
                set_part_state(connection, s2e1, Available)?;
                connection.execute("INSERT INTO media_file (part_id) VALUES (?1)", [s2e1.get()])?;
                let future_only = chosen(&[], &[], true);
                let narrowed =
                    rescope(connection, &bus, want.id, future_only, TODAY, Commit::Apply)?;
                assert_eq!(narrowed.skipped.len(), 3, "{narrowed:?}");
                assert_eq!(narrowed.want.state, WantState::Waiting, "nothing in scope");
                assert!(
                    states(connection, title).iter().all(|p| p.2 == Skipped),
                    "every known Part is skipped"
                );

                let widened = rescope(
                    connection,
                    &bus,
                    want.id,
                    Scope::default(),
                    TODAY,
                    Commit::Apply,
                )?;
                assert_eq!(widened.unskipped.len(), 4);
                assert_eq!(
                    states(connection, title),
                    [
                        (1, 1, Missing),
                        (1, 2, Missing),
                        (2, 1, Available),
                        (3, 1, Unreleased)
                    ],
                    "the filed Part is available again"
                );
                let scoped: i64 = connection.query_row(
                    "SELECT count(*) FROM event WHERE name = 'want_rescoped'",
                    [],
                    |row| row.get(0),
                )?;
                assert_eq!(scoped, 3, "a plan logs nothing");
                Ok(())
            })
            .await
            .unwrap();
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn migration_rewrites_old_scopes_and_skips_parts_outside() {
        let mut connection = Connection::open_in_memory().unwrap();
        let [first, second, third, later @ ..] = crate::MIGRATIONS.steps else {
            panic!("expected at least three store migrations")
        };
        connection.execute_batch(first).unwrap();
        connection.execute_batch(second).unwrap();
        connection
            .execute_batch(
                r#"INSERT INTO title (id, kind, name) VALUES
                    (1, 'film', 'Dune'), (2, 'series', 'A'), (3, 'series', 'B'), (4, 'series', 'C'),
                    (5, 'film', 'Up');
                INSERT INTO part (id, title_id, state, season, number) VALUES
                    (1, 1, 'missing', NULL, NULL),
                    (2, 2, 'missing', 1, 1), (3, 2, 'available', 2, 1),
                    (4, 3, 'missing', 1, 1), (5, 3, 'missing', 1, 2),
                    (6, 4, 'available', 1, 1), (7, 5, 'missing', NULL, NULL);
                INSERT INTO want (title_id, scope, profile_id, library_id) VALUES
                    (1, '"all"', 'hd', 'films'), (2, '{"seasons":[2]}', 'hd', 'tv'),
                    (3, '{"parts":[5]}', 'hd', 'tv'), (4, '"future"', 'hd', 'tv'),
                    (5, '{"seasons":[1]}', 'hd', 'films');"#,
            )
            .unwrap();
        connection.execute_batch(third).unwrap();
        for step in later {
            connection.execute_batch(step).unwrap();
        }
        let transaction = connection.transaction().unwrap();
        let scopes: Vec<Scope> = list(&transaction)
            .unwrap()
            .into_iter()
            .map(|want| want.scope)
            .collect();
        assert_eq!(
            scopes,
            [
                Scope::default(),
                chosen(&[2], &[], false),
                chosen(&[], &[(1, 2)], false),
                chosen(&[], &[], true),
                Scope::default(),
            ]
        );
        let skipped: Vec<i64> = transaction
            .prepare("SELECT id FROM part WHERE state = 'skipped' ORDER BY id")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(skipped, [2, 4, 6]);
    }

    #[tokio::test]
    async fn unreleased_parts_go_missing_once_out() {
        let path = temp_path("mark-out");
        let store = Store::new(StoreSettings { path: path.clone() }, &[]);
        let (out, states) = store
            .call(|connection| {
                let want = add(connection, &EventBus::default(), input())?;
                connection.execute(
                    "INSERT INTO part (title_id, state, digital) VALUES
                     (?1, 'unreleased', '2021-11-23'), (?1, 'unreleased', '2099-01-01'),
                     (?1, 'available', '2021-11-23')",
                    [want.title.id.get()],
                )?;
                let out = mark_out(connection, "2026-12-11")?;
                let states: Vec<PartState> = parts(connection, want.title.id)?
                    .iter()
                    .map(|p| p.state)
                    .collect();
                Ok((out, states))
            })
            .await
            .unwrap();
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(states.contains(&PartState::Missing), "{states:?}");
        assert!(states.contains(&PartState::Unreleased), "{states:?}");
        assert!(states.contains(&PartState::Available), "{states:?}");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}
