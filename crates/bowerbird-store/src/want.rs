//! Want, Title and Part rows.

use std::collections::HashSet;
use std::str::FromStr;

use bowerbird_core::id::{LibraryId, PartId, ProfileId, TitleId, WantId};
use bowerbird_core::plugin::{PartMetadata, ReleaseDates, TitleMetadata};
use bowerbird_core::{
    Announced, Event, EventBus, ExternalIds, Kind, Part, PartChange, PartState, Scope, Selection,
    StoredWantState, Title, Want, WantState,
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
    pub scope: Scope,
    pub profile_id: ProfileId,
    pub library_id: LibraryId,
}

/// Adds the Want with a new Title, `pending` until a metadata source matches it, and
/// publishes `want_added` once committed.
pub fn add(
    connection: &mut Connection,
    bus: &EventBus,
    input: NewWant,
) -> Result<Want, StoreError> {
    check_scope(input.kind, &input.scope)?;
    let transaction = connection.transaction()?;
    transaction.execute(
        "INSERT INTO title (kind, name, year) VALUES (?1, ?2, ?3)",
        (input.kind.as_str(), &input.name, input.year),
    )?;
    let title_id = transaction.last_insert_rowid();
    transaction.execute(
        "INSERT INTO want (title_id, scope, profile_id, library_id, state)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        (
            title_id,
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

/// Fills a pending Want's Title from a metadata source and adds its Parts, each
/// `missing` or `unreleased` by its release dates on `today`. The Want leaves `pending`,
/// so its state derives from the Parts from now on. Publishes `want_matched`.
pub fn match_title(
    connection: &mut Connection,
    bus: &EventBus,
    id: WantId,
    metadata: &TitleMetadata,
    today: &str,
) -> Result<Want, StoreError> {
    let transaction = connection.transaction()?;
    let want = get(&transaction, id)?;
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
    transaction.execute(
        "UPDATE title SET name = ?2, year = COALESCE(?3, year), tmdb_id = ?4, imdb_id = ?5,
         tvdb_id = ?6 WHERE id = ?1",
        (
            want.title.id.get(),
            &metadata.name,
            metadata.year,
            sql_id(metadata.ids.tmdb_id)?,
            &metadata.ids.imdb_id,
            sql_id(metadata.ids.tvdb_id)?,
        ),
    )?;
    for part in &metadata.parts {
        add_part(&transaction, &want, part, Announced::Before, today)?;
    }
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
         tvdb_id = COALESCE(?4, tvdb_id) WHERE id = ?1",
        (
            title_id.get(),
            sql_id(metadata.ids.tmdb_id)?,
            &metadata.ids.imdb_id,
            sql_id(metadata.ids.tvdb_id)?,
        ),
    )?;
    let existing = parts(&transaction, title_id)?;
    let mut refreshed = Refreshed::default();
    for part in &metadata.parts {
        let same = existing
            .iter()
            .find(|p| (p.season, p.number) == (part.season, part.number));
        match same {
            None => refreshed.added.push(add_part(
                &transaction,
                &want,
                part,
                Announced::Later,
                today,
            )?),
            Some(known) if known.release_dates != part.release_dates => {
                let dates = &part.release_dates;
                transaction.execute(
                    "UPDATE part SET cinema = ?2, digital = ?3, physical = ?4, air = ?5
                     WHERE id = ?1",
                    (
                        known.id.get(),
                        &dates.cinema,
                        &dates.digital,
                        &dates.physical,
                        &dates.air,
                    ),
                )?;
                refreshed.redated.push(known.id);
            }
            Some(_) => {}
        }
    }
    transaction.commit()?;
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
        release_dates: metadata.release_dates.clone(),
    };
    let state = want.scope.resolve(&part, announced, false, today);
    let dates = &part.release_dates;
    connection.execute(
        "INSERT INTO part (title_id, state, season, number, cinema, digital, physical, air)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        (
            want.title.id.get(),
            state.as_str(),
            part.season,
            part.number,
            &dates.cinema,
            &dates.digital,
            &dates.physical,
            &dates.air,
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
    let (mut unskipped, mut skipped) = (Vec::new(), Vec::new());
    for part in parts(&transaction, want.title.id)? {
        let has_file = part.state == PartState::Skipped && has_file(&transaction, part.id)?;
        let to = scope.resolve(&part, Announced::Before, has_file, today);
        if to == part.state {
            continue;
        }
        set_part_state(&transaction, part.id, to)?;
        let change = PartChange { part, to };
        if to == PartState::Skipped {
            skipped.push(change);
        } else {
            unskipped.push(change);
        }
    }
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

/// Reads the library area's `media_file` table, which the binary always migrates. Only
/// live rows count, as in `media_file::live`: a replaced row's file is gone.
fn has_file(connection: &Connection, id: PartId) -> Result<bool, StoreError> {
    Ok(connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM media_file WHERE part_id = ?1 AND replaced_by IS NULL)",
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
    /// Parts not `skipped`.
    pub parts_wanted: u32,
    /// Of those, the ones in the Library.
    pub parts_available: u32,
    /// Wants for it that are not cancelled; 0 for a Title only adopted from disk.
    pub want_count: u32,
}

/// One page of Titles by name, and how many match the filter in all.
pub fn titles(
    connection: &Connection,
    filter: &TitleFilter,
) -> Result<(Vec<TitleSummary>, u32), StoreError> {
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
    let total: u32 = connection.query_row(
        &format!("SELECT count(*) FROM title WHERE {condition}"),
        (kinds.as_deref(), name.as_deref()),
        |row| row.get(0),
    )?;
    let mut statement = connection.prepare(&format!(
        "SELECT {TITLE_COLUMNS},
             (SELECT count(*) FROM part WHERE part.title_id = title.id AND part.state != ?3),
             (SELECT count(*) FROM part WHERE part.title_id = title.id AND part.state = ?4),
             (SELECT count(*) FROM want WHERE want.title_id = title.id
                 AND want.state IS NOT ?7)
         FROM title WHERE {condition}
         ORDER BY title.name COLLATE NOCASE, title.year, title.id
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
        ),
        |row| {
            Ok(TitleSummary {
                title: read_title(row, 0)?,
                parts_wanted: row.get(7)?,
                parts_available: row.get(8)?,
                want_count: row.get(9)?,
            })
        },
    )?;
    let titles = rows.collect::<Result<Vec<_>, rusqlite::Error>>()?;
    Ok((titles, total))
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

/// A `missing` Part of a Want.
#[derive(Debug, Clone, PartialEq)]
pub struct WantedPart {
    pub want_id: WantId,
    pub part: Part,
}

/// Every `missing` Part of a matched Want that is not paused or cancelled,
/// oldest Want first. A Part two Wants cover is listed once, under the older.
pub fn missing(connection: &Connection) -> Result<Vec<WantedPart>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT want.id, part.id, part.title_id, part.state, part.season, part.number,
             part.cinema, part.digital, part.physical, part.air
         FROM want JOIN part ON part.title_id = want.title_id
         WHERE want.state IS NULL AND part.state = ?1
         ORDER BY want.id, part.season, part.number, part.id",
    )?;
    let rows = statement.query_map([PartState::Missing.as_str()], |row| {
        let part = Part {
            id: PartId::new(row.get(1)?),
            title_id: TitleId::new(row.get(2)?),
            state: parsed(row, 3)?,
            season: row.get(4)?,
            number: row.get(5)?,
            release_dates: ReleaseDates {
                cinema: row.get(6)?,
                digital: row.get(7)?,
                physical: row.get(8)?,
                air: row.get(9)?,
            },
        };
        Ok((WantId::new(row.get(0)?), part))
    })?;
    let mut seen = HashSet::new();
    let mut wanted = Vec::new();
    for row in rows {
        let (want_id, part) = row?;
        if seen.insert(part.id) {
            wanted.push(WantedPart { want_id, part });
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
    let wanted = comparable(name);
    // A name with no letters or digits would match every other such name.
    if !wanted.is_empty() {
        let mut statement = connection
            .prepare("SELECT id, name FROM title WHERE kind = ?1 AND year = ?2 ORDER BY id")?;
        let rows = statement.query_map((Kind::Film.as_str(), year), |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })?;
        for row in rows {
            let (id, existing) = row?;
            if comparable(&existing) == wanted {
                return Ok((TitleId::new(id), false));
            }
        }
    }
    connection.execute(
        "INSERT INTO title (kind, name, year) VALUES (?1, ?2, ?3)",
        (Kind::Film.as_str(), name, year),
    )?;
    Ok((TitleId::new(connection.last_insert_rowid()), true))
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

pub fn set_part_state(
    connection: &Connection,
    id: PartId,
    state: PartState,
) -> Result<(), StoreError> {
    connection.execute(
        "UPDATE part SET state = ?2 WHERE id = ?1",
        (id.get(), state.as_str()),
    )?;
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

/// Lowercase letters and digits only, so `Spider-Man` matches `Spider Man` and a colon
/// the filesystem turned into ` - ` still matches the Title.
pub fn comparable(name: &str) -> String {
    let kept = name.chars().filter(|c| c.is_alphanumeric());
    kept.flat_map(char::to_lowercase).collect()
}

const PART_SELECT: &str =
    "SELECT id, title_id, state, season, number, cinema, digital, physical, air FROM part";

fn read_part(row: &Row<'_>) -> rusqlite::Result<Part> {
    Ok(Part {
        id: PartId::new(row.get(0)?),
        title_id: TitleId::new(row.get(1)?),
        state: parsed(row, 2)?,
        season: row.get(3)?,
        number: row.get(4)?,
        release_dates: ReleaseDates {
            cinema: row.get(5)?,
            digital: row.get(6)?,
            physical: row.get(7)?,
            air: row.get(8)?,
        },
    })
}

/// The seven `TITLE_COLUMNS` from `first` on.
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
    })
}

const TITLE_COLUMNS: &str =
    "title.id, title.kind, title.name, title.year, title.tmdb_id, title.imdb_id, title.tvdb_id";

const SELECT: &str = "SELECT want.id, want.scope, want.profile_id, want.library_id, want.state,
        want.added_at, title.id, title.kind, title.name, title.year, title.tmdb_id,
        title.imdb_id, title.tvdb_id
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
        let (page, total, shows, literal) = store
            .call(|connection| {
                for (kind, name) in [
                    (Kind::Film, "Alien"),
                    (Kind::Film, "Aliens"),
                    (Kind::Series, "Alien: Earth"),
                    (Kind::Film, "100%_Wolf"),
                ] {
                    connection.execute(
                        "INSERT INTO title (kind, name) VALUES (?1, ?2)",
                        (kind.as_str(), name),
                    )?;
                }
                connection.execute(
                    "INSERT INTO part (title_id, state) VALUES (1, 'available'), (3, 'skipped'),
                     (3, 'missing')",
                    [],
                )?;
                let filter = |kinds: Vec<Kind>, name: &str, offset| TitleFilter {
                    kinds,
                    name: Some(name.to_owned()),
                    offset,
                    limit: 1,
                };
                let (page, total) = titles(connection, &filter(vec![], "ALIEN", 1))?;
                let (shows, _) = titles(connection, &filter(vec![Kind::Series], "alien", 0))?;
                let (literal, _) = titles(connection, &filter(vec![], "%_", 0))?;
                Ok((page, total, shows, literal))
            })
            .await
            .unwrap();
        assert_eq!(total, 3, "case aside, every Kind");
        assert_eq!(page[0].title.name, "Alien: Earth", "second by name");
        assert_eq!((shows[0].parts_wanted, shows[0].parts_available), (1, 0));
        assert_eq!(
            literal[0].title.name, "100%_Wolf",
            "% and _ match themselves"
        );
        assert_eq!(literal.len(), 1);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn comparable_names() {
        assert_eq!(comparable("Spider-Man: No Way Home"), "spidermannowayhome");
        assert_eq!(
            comparable("Spider-Man - No Way Home"),
            comparable("Spider Man: No Way Home")
        );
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
            name: "Severance".into(),
            year: Some(2022),
            ids: ExternalIds::default(),
            parts: vec![
                episode(1, 1, "2022-02-18"),
                episode(1, 2, "2022-02-18"),
                episode(2, 1, "2025-01-17"),
                episode(3, 1, "2099-01-01"),
            ],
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

    #[tokio::test]
    async fn a_scope_narrows_and_widens_without_losing_files() {
        use PartState::{Available, Missing, Skipped, Unreleased};
        const TODAY: &str = "2026-12-11";
        let path = temp_path("scope");
        let store = Store::new(StoreSettings { path: path.clone() }, &[]);
        store
            .call(|connection| {
                // The library area's table, which rescope reads.
                connection.execute_batch(
                    "CREATE TABLE media_file (id INTEGER PRIMARY KEY, part_id INTEGER,
                         replaced_by INTEGER)",
                )?;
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
