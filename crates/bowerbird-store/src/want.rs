//! Want, Title and Part rows.

use std::collections::HashSet;
use std::str::FromStr;

use bowerbird_core::id::{LibraryId, PartId, ProfileId, TitleId, WantId};
use bowerbird_core::plugin::{ReleaseDates, TitleMetadata};
use bowerbird_core::{
    Event, EventBus, ExternalIds, Kind, Part, PartState, Scope, StoredWantState, Title, Want,
    WantState,
};
use rusqlite::types::Type;
use rusqlite::{Connection, OptionalExtension, Row};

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
        "UPDATE title SET name = ?2, year = COALESCE(?3, year), tmdb_id = ?4, imdb_id = ?5 WHERE id = ?1",
        (
            want.title.id.get(),
            &metadata.name,
            metadata.year,
            metadata
                .ids
                .tmdb_id
                .map(i64::try_from)
                .transpose()
                .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?,
            &metadata.ids.imdb_id,
        ),
    )?;
    for part in &metadata.parts {
        let state = if part.release_dates.is_out(today) {
            PartState::Missing
        } else {
            PartState::Unreleased
        };
        let dates = &part.release_dates;
        transaction.execute(
            "INSERT INTO part (title_id, state, season, number, cinema, digital, physical)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            (
                want.title.id.get(),
                state.as_str(),
                part.season,
                part.number,
                &dates.cinema,
                &dates.digital,
                &dates.physical,
            ),
        )?;
    }
    transaction.execute("UPDATE want SET state = NULL WHERE id = ?1", [id.get()])?;
    let want = get(&transaction, id)?;
    let event = event_log::append(&transaction, &Event::WantMatched { want: want.clone() })?;
    transaction.commit()?;
    bus.publish(event);
    Ok(want)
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

/// A `missing` Part in the scope of a Want.
#[derive(Debug, Clone, PartialEq)]
pub struct WantedPart {
    pub want_id: WantId,
    pub part: Part,
}

/// Every `missing` Part in scope of a matched Want that is not paused or cancelled,
/// oldest Want first. A Part two Wants cover is listed once, under the older.
pub fn missing(connection: &Connection) -> Result<Vec<WantedPart>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT want.id, want.scope, part.id, part.title_id, part.state, part.season,
             part.number, part.cinema, part.digital, part.physical
         FROM want JOIN part ON part.title_id = want.title_id
         WHERE want.state IS NULL AND part.state = ?1
         ORDER BY want.id, part.season, part.number, part.id",
    )?;
    let rows = statement.query_map([PartState::Missing.as_str()], |row| {
        let scope: String = row.get(1)?;
        let scope: Scope = serde_json::from_str(&scope).map_err(|e| invalid(1, e))?;
        let part = Part {
            id: PartId::new(row.get(2)?),
            title_id: TitleId::new(row.get(3)?),
            state: parsed(row, 4)?,
            season: row.get(5)?,
            number: row.get(6)?,
            release_dates: ReleaseDates {
                cinema: row.get(7)?,
                digital: row.get(8)?,
                physical: row.get(9)?,
            },
        };
        Ok((WantId::new(row.get(0)?), scope, part))
    })?;
    let mut seen = HashSet::new();
    let mut wanted = Vec::new();
    for row in rows {
        let (want_id, scope, part) = row?;
        if scope.covers(&part) && seen.insert(part.id) {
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
    "SELECT id, title_id, state, season, number, cinema, digital, physical FROM part";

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
        },
    })
}

const SELECT: &str = "SELECT want.id, want.scope, want.profile_id, want.library_id, want.state,
        want.added_at, title.id, title.kind, title.name, title.year, title.tmdb_id,
        title.imdb_id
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
            title: Title {
                id: TitleId::new(row.get(6)?),
                kind: parsed(row, 7)?,
                name: row.get(8)?,
                year: row.get(9)?,
                ids: ExternalIds {
                    tmdb_id: row
                        .get::<_, Option<i64>>(10)?
                        .map(u64::try_from)
                        .transpose()
                        .map_err(|e| invalid(10, e))?,
                    imdb_id: row.get(11)?,
                },
            },
        })
    }

    fn into_want(self, connection: &Connection) -> Result<Want, StoreError> {
        let state = match self.stored {
            Some(stored) => stored.into(),
            None => {
                let parts = parts(connection, self.title.id)?;
                let in_scope = parts
                    .iter()
                    .filter(|part| self.scope.covers(part))
                    .map(|part| part.state);
                WantState::derive(None, in_scope)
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
            scope: Scope::All,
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
                let mut input = input();
                input.scope = Scope::Seasons(vec![1]);
                let want = add(connection, &EventBus::default(), input)?;
                connection.execute(
                    "UPDATE want SET state = NULL WHERE id = ?1",
                    [want.id.get()],
                )?;
                connection.execute(
                    "INSERT INTO part (title_id, state, season, number) VALUES
                     (?1, 'available', 1, 1), (?1, 'needs_help', 2, 1)",
                    [want.title.id.get()],
                )?;
                get(connection, want.id)
            })
            .await
            .unwrap();
        assert_eq!(want.state, WantState::Fulfilled, "season 2 is out of scope");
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
