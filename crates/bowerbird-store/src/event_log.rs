//! The append-only `event` table; triggers reject updates and deletes. Append in the
//! same transaction as the change the Event describes, so the log never disagrees with
//! the state, and publish the returned [`LoggedEvent`] on the bus after commit.

use std::collections::BTreeSet;
use std::sync::Mutex;

use bowerbird_core::id::{EventId, TitleId};
use bowerbird_core::{Event, LoggedEvent};
use rusqlite::{Connection, OptionalExtension, Row, params_from_iter};

use crate::store::StoreError;

pub fn append(connection: &Connection, event: &Event) -> Result<LoggedEvent, StoreError> {
    let payload = serde_json::to_string(event)?;
    let id = EventId::generate();
    let happened_at = connection.query_row(
        "INSERT INTO event (id, seq, name, payload)
         VALUES (?1, (SELECT coalesce(max(seq), 0) + 1 FROM event), ?2, ?3)
         RETURNING happened_at",
        (&id, event.name(), payload),
        |row| row.get(0),
    )?;
    Ok(LoggedEvent {
        id,
        happened_at,
        event: event.clone(),
    })
}

/// The Title an Event is about, wherever its kind keeps it. `event_title` in tables.sql
/// indexes this exact text: a query spelling it otherwise walks the log. The UI's
/// `titleIdOf` in Activity.tsx reads the same three paths.
const TITLE_ID: &str = "coalesce(json_extract(payload, '$.title.id'), \
    json_extract(payload, '$.want.title.id'), json_extract(payload, '$.warning.title.id'))";

#[derive(Debug, Clone, Default)]
pub struct Recent {
    pub name: Option<String>,
    pub title_id: Option<TitleId>,
    pub before: Option<EventId>,
    /// Also turns the order oldest first. Unlike the Sink's [`after`], an Event id the log
    /// does not hold is `NotFound`: an agent asked about that Event, a Sink only resumes.
    pub after: Option<EventId>,
    pub offset: u32,
    pub limit: u32,
}

/// Newest first unless `after` is set, and how many match across every page. A `before`
/// or `after` Event id the log does not hold (pruned, or never logged) is `NotFound`.
pub fn recent(
    connection: &Connection,
    query: &Recent,
) -> Result<(Vec<LoggedEvent>, u32), StoreError> {
    let mut filter = String::from(" FROM event WHERE 1 = 1");
    let mut params: Vec<rusqlite::types::Value> = Vec::new();
    if let Some(name) = &query.name {
        filter.push_str(" AND name = ?");
        params.push(name.clone().into());
    }
    if let Some(title_id) = &query.title_id {
        filter.push_str(&format!(" AND {TITLE_ID} = ?"));
        params.push(title_id.to_string().into());
    }
    if let Some(before) = &query.before {
        filter.push_str(" AND seq < ?");
        params.push(seq_of(connection, before)?.into());
    }
    if let Some(after) = &query.after {
        filter.push_str(" AND seq > ?");
        params.push(seq_of(connection, after)?.into());
    }
    let total = connection.query_row(
        &format!("SELECT count(*){filter}"),
        params_from_iter(&params),
        |row| row.get(0),
    )?;
    params.push(i64::from(query.limit).into());
    params.push(i64::from(query.offset).into());
    let order = if query.after.is_some() { "" } else { " DESC" };
    let mut statement = connection.prepare(&format!(
        "SELECT id, happened_at, payload, name{filter} ORDER BY seq{order} LIMIT ? OFFSET ?"
    ))?;
    let rows = statement.query_map(params_from_iter(params), read)?;
    Ok((rows.collect::<Result<_, _>>()?, total))
}

/// When the oldest Event kept was logged; `None` while the log is empty.
pub fn oldest_at(connection: &Connection) -> Result<Option<String>, StoreError> {
    let oldest =
        connection.query_row("SELECT min(happened_at) FROM event", [], |row| row.get(0))?;
    Ok(oldest)
}

/// Oldest first: what a Sink reads to catch up. `None` reads from the start; an id the log
/// does not hold reads nothing.
pub fn after(
    connection: &Connection,
    after: Option<&EventId>,
    limit: u32,
) -> Result<Vec<LoggedEvent>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT id, happened_at, payload, name FROM event
         WHERE seq > CASE WHEN ?1 IS NULL THEN 0 ELSE (SELECT seq FROM event WHERE id = ?1) END
         ORDER BY seq LIMIT ?2",
    )?;
    let rows = statement.query_map((after, limit), read)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn seq_of(connection: &Connection, id: &EventId) -> Result<i64, StoreError> {
    connection
        .query_row("SELECT seq FROM event WHERE id = ?1", [id], |row| {
            row.get(0)
        })
        .optional()?
        .ok_or_else(|| StoreError::NotFound(format!("Event {id}")))
}

pub fn contains(connection: &Connection, id: &EventId) -> Result<bool, StoreError> {
    let found = connection
        .query_row("SELECT 1 FROM event WHERE id = ?1", [id], |_| Ok(()))
        .optional()?;
    Ok(found.is_some())
}

/// `None` while the log is empty.
pub fn last_id(connection: &Connection) -> Result<Option<EventId>, StoreError> {
    let id = connection
        .query_row(
            "SELECT id FROM event ORDER BY seq DESC LIMIT 1",
            [],
            |row| row.get(0),
        )
        .optional()?;
    Ok(id)
}

/// Reads `id, happened_at, payload, name`. A payload this build cannot decode reads as
/// [`Event::Unreadable`], logged once per process, so one row breaks only itself.
fn read(row: &Row<'_>) -> rusqlite::Result<LoggedEvent> {
    let id: EventId = row.get(0)?;
    let payload: String = row.get(2)?;
    let event = match serde_json::from_str(&payload) {
        Ok(event) => event,
        Err(error) => unreadable(&id, row.get(3)?, &error),
    };
    Ok(LoggedEvent {
        id,
        happened_at: row.get(1)?,
        event,
    })
}

// Process-wide, not per connection: events.md logs a bad row once per process. Bounded by the
// number of bad rows.
static UNREADABLE_LOGGED: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

fn unreadable(id: &EventId, stored_name: String, error: &serde_json::Error) -> Event {
    let error = error.to_string();
    let first = UNREADABLE_LOGGED
        .lock()
        .map_or(true, |mut logged| logged.insert(id.to_string()));
    if first {
        tracing::error!(event_id = %id, name = %stored_name, %error, "a logged Event does not decode");
    }
    Event::Unreadable { stored_name, error }
}

#[cfg(test)]
mod tests {
    use bowerbird_core::id::{WantId, WarningId};
    use bowerbird_core::{
        ExternalIds, Kind, Scope, Title, Want, WantProgress, WantState, Warning, WarningKind,
    };

    use super::*;

    fn skipped(by: &str) -> Event {
        Event::OnboardingSkipped { by: by.into() }
    }

    #[test]
    fn a_row_that_does_not_decode_reads_as_unreadable_and_the_rest_read() {
        let connection = Connection::open_in_memory().unwrap();
        connection
            .execute_batch(include_str!("../tables.sql"))
            .unwrap();
        let before = append(&connection, &skipped("user_a")).unwrap();
        let bad = EventId::generate();
        connection
            .execute(
                "INSERT INTO event (id, seq, name, payload)
                 VALUES (?1, 2, 'title_changed', ?2)",
                (&bad, r#"{"name":"title_changed","title":7}"#),
            )
            .unwrap();
        let later = append(&connection, &skipped("user_b")).unwrap();

        let query = Recent {
            limit: 10,
            ..Recent::default()
        };
        let (read, total) = recent(&connection, &query).unwrap();
        assert_eq!(total, 3);
        let ids: Vec<&str> = read.iter().map(|logged| logged.id.as_str()).collect();
        assert_eq!(ids, [later.id.as_str(), bad.as_str(), before.id.as_str()]);
        let Event::Unreadable { stored_name, error } = &read[1].event else {
            panic!("{:?}", read[1]);
        };
        assert_eq!(stored_name, "title_changed");
        assert!(!error.is_empty());
        let caught_up = after(&connection, None, 10).unwrap();
        assert_eq!(caught_up.len(), 3, "a Sink reads past it");
    }

    fn title(name: &str) -> Title {
        Title {
            id: TitleId::generate(),
            kind: Kind::Film,
            name: name.into(),
            year: None,
            ids: ExternalIds::default(),
            poster: None,
            aliases: Vec::new(),
            profile_id: None,
            never_upgrade: false,
            follow: false,
            removed: false,
            needs_pick: false,
            tags: Vec::new(),
            show_type: None,
        }
    }

    /// One Event of each place a Title sits in: `title`, `want.title`, `warning.title`.
    fn about(title: &Title) -> [Event; 3] {
        let want = Want {
            id: WantId::generate(),
            title: title.clone(),
            scope: Scope::default(),
            matched: false,
            progress: WantProgress::default(),
            state: WantState::Missing,
            added_at: "2026-12-11T00:00:00Z".into(),
        };
        let warning = Warning {
            id: WarningId::generate(),
            kind: WarningKind::FileGone,
            title: Some(title.clone()),
            root_id: None,
            metadata_source: None,
            indexer_id: None,
            want_id: None,
            parts: Vec::new(),
            paths: Vec::new(),
            reason: None,
            message: String::new(),
            answers: Vec::new(),
            raised_at: "2026-12-11T00:00:00Z".into(),
            dismissed: None,
        };
        [
            Event::TitleChanged {
                by: None,
                title: title.clone(),
                change: None,
                choose_at: None,
            },
            Event::WantCancelled { by: None, want },
            Event::WarningClosed { warning },
        ]
    }

    fn ids(events: &[LoggedEvent]) -> Vec<&str> {
        events.iter().map(|logged| logged.id.as_str()).collect()
    }

    #[test]
    fn a_title_before_and_after_pick_their_events() {
        let connection = Connection::open_in_memory().unwrap();
        connection
            .execute_batch(include_str!("../tables.sql"))
            .unwrap();
        let dune = title("Dune");
        let alien = title("Alien");
        let mut logged = Vec::new();
        for (a, b) in about(&dune).iter().zip(about(&alien).iter()) {
            logged.push(append(&connection, a).unwrap());
            logged.push(append(&connection, b).unwrap());
        }
        let dunes: Vec<&str> = logged.iter().step_by(2).map(|l| l.id.as_str()).collect();
        let query = |change: &dyn Fn(&mut Recent)| {
            let mut query = Recent {
                limit: 10,
                ..Recent::default()
            };
            change(&mut query);
            recent(&connection, &query).unwrap()
        };

        let (read, total) = query(&|q| q.title_id = Some(dune.id.clone()));
        assert_eq!(total, 3);
        assert_eq!(ids(&read), [dunes[2], dunes[1], dunes[0]]);

        let (read, total) = query(&|q| {
            q.title_id = Some(dune.id.clone());
            q.before = Some(logged[4].id.clone());
        });
        assert_eq!((ids(&read), total), (vec![dunes[1], dunes[0]], 2));

        let (read, total) = query(&|q| q.after = Some(logged[3].id.clone()));
        assert_eq!(total, 2, "oldest first");
        assert_eq!(ids(&read), [logged[4].id.as_str(), logged[5].id.as_str()]);

        let gone = Recent {
            before: Some(EventId::generate()),
            limit: 10,
            ..Recent::default()
        };
        assert!(matches!(
            recent(&connection, &gone),
            Err(StoreError::NotFound(_))
        ));
    }
}
