//! The append-only `event` table; triggers reject updates, and deletes of rows younger than
//! a day. Append in the same transaction as the change the Event describes, so the log
//! never disagrees with the state, and publish the returned [`LoggedEvent`] on the bus
//! after commit.

use std::collections::BTreeMap;

use crate::id::{EventId, TitleId};
use crate::page::{Offset, Page};
use crate::title::DESCRIBED;
use crate::{ConfigAction, Event, LoggedEvent};
use rusqlite::{Connection, OptionalExtension, Row, params_from_iter};
use serde_json::Value;

use crate::store::database::StoreError;
use crate::store::record;

/// Logs `event` without its Titles' [`DESCRIBED`] fields, and answers it as logged.
pub fn append(connection: &Connection, event: &Event) -> Result<LoggedEvent, StoreError> {
    let mut payload = serde_json::to_value(event)?;
    forget_described(&mut payload);
    let event: Event = serde_json::from_value(payload.clone())?;
    let payload = payload.to_string();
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
        event,
    })
}

/// Drops [`DESCRIBED`] from each Title the payload holds, wherever an Event kind keeps one:
/// [`TITLE_ID`]'s paths and `warning.titles`. True when any field went.
fn forget_described(payload: &mut Value) -> bool {
    let mut forgot = false;
    let mut forget = |title: Option<&mut Value>| {
        if let Some(Value::Object(fields)) = title {
            for field in DESCRIBED {
                forgot |= fields.remove(field).is_some();
            }
        }
    };
    forget(payload.pointer_mut("/title"));
    forget(payload.pointer_mut("/want/title"));
    forget(payload.pointer_mut("/warning/title"));
    if let Some(Value::Array(titles)) = payload.pointer_mut("/warning/titles") {
        for title in titles.iter_mut() {
            forget(Some(title));
        }
    }
    forgot
}

/// Rewrites without their Titles' [`DESCRIBED`] fields up to `limit` Events after `seq`
/// logged before `before` (Unix seconds): those logged by an older build hold them. Answers how
/// [`Forgot`].
///
/// The log refuses updates, so each row goes and comes back with its id, `seq` and time: a
/// Sink's cursor and a Live stream's `after` still find it.
pub fn forget_described_before(
    connection: &mut Connection,
    before: i64,
    seq: i64,
    limit: u32,
) -> Result<Forgot, StoreError> {
    // A cheap filter; `forget_described` decides.
    let holds = DESCRIBED.map(|field| format!("payload LIKE '%\"{field}\":%'"));
    let transaction = connection.transaction()?;
    let rows: Vec<(i64, String, String, String, String)> = transaction
        .prepare(&format!(
            "SELECT seq, id, happened_at, name, payload FROM event
             WHERE seq > ?1 AND happened_at < strftime('%Y-%m-%dT%H:%M:%SZ', ?2, 'unixepoch')
               AND ({})
             ORDER BY seq LIMIT ?3",
            holds.join(" OR ")
        ))?
        .query_map((seq, before, limit), |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
            ))
        })?
        .collect::<Result<_, _>>()?;
    let mut rewritten = 0;
    for (seq, id, happened_at, name, payload) in &rows {
        // One that does not decode is skipped by every reader already.
        let Ok(mut payload) = serde_json::from_str::<Value>(payload) else {
            continue;
        };
        if !forget_described(&mut payload) {
            continue;
        }
        transaction.execute("DELETE FROM event WHERE seq = ?1", [seq])?;
        transaction.execute(
            "INSERT INTO event (id, seq, happened_at, name, payload) VALUES (?1, ?2, ?3, ?4, ?5)",
            (id, seq, happened_at, name, payload.to_string()),
        )?;
        rewritten += 1;
    }
    transaction.commit()?;
    let more = rows.len() == limit as usize;
    Ok(Forgot {
        rewritten,
        next_seq: rows.last().filter(|_| more).map(|row| row.0),
    })
}

/// What one [`forget_described_before`] batch did.
#[derive(Debug)]
pub struct Forgot {
    pub rewritten: u64,
    /// The last `seq` read, while there may be more.
    pub next_seq: Option<i64>,
}

/// The Title an Event is about, wherever its kind keeps it. `event_title` in tables.sql
/// indexes this exact text: a query spelling it otherwise walks the log. The UI's
/// `titleIdOf` in Activity.tsx and [`forget_described`] read the same three paths.
const TITLE_ID: &str = "coalesce(json_extract(payload, '$.title.id'), \
    json_extract(payload, '$.want.title.id'), json_extract(payload, '$.warning.title.id'))";

/// The Events a list shows: a name without a dot is an older build's, which no Event has now.
const SHOWN: &str = "instr(name, '.') > 0";

#[derive(Debug, Clone, Default)]
pub struct Recent {
    /// Empty for every name.
    pub names: Vec<String>,
    pub title_id: Option<TitleId>,
    pub before: Option<EventId>,
    pub after: Option<EventId>,
    /// From the oldest Event kept.
    pub oldest_first: bool,
    pub offset: Offset,
    pub limit: u32,
}

/// Newest first unless `oldest_first` or `after` is set. `total` and `next_offset` count
/// rows, a skipped one too, so paging neither repeats nor misses an Event. With `after`,
/// a page is empty only at the end of the log, as with [`after`], so a reader following
/// it never stalls on a run of rows that do not decode. A `before` or `after` Event id the
/// log does not hold (pruned, or never logged) is `NotFound`; a Sink's [`after`] only
/// resumes.
pub fn recent(connection: &Connection, query: &Recent) -> Result<Page<LoggedEvent>, StoreError> {
    let mut filter = format!(" FROM event WHERE {SHOWN}");
    let mut params: Vec<rusqlite::types::Value> = Vec::new();
    if !query.names.is_empty() {
        let marks = vec!["?"; query.names.len()].join(", ");
        filter.push_str(&format!(" AND name IN ({marks})"));
        params.extend(query.names.iter().map(|name| name.clone().into()));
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
    let total: u32 = connection.query_row(
        &format!("SELECT count(*){filter}"),
        params_from_iter(&params),
        |row| row.get(0),
    )?;
    params.push(i64::from(query.limit).into());
    let order = if query.oldest_first || query.after.is_some() {
        ""
    } else {
        " DESC"
    };
    let mut statement = connection.prepare(&format!(
        "SELECT id, happened_at, payload, name{filter} ORDER BY seq{order} LIMIT ? OFFSET ?"
    ))?;
    let mut offset = query.offset;
    loop {
        let at = rusqlite::types::Value::from(i64::from(offset.get()));
        let rows = statement
            .query_map(params_from_iter(params.iter().chain([&at])), read)?
            .collect::<Result<Vec<_>, _>>()?;
        let page = Page::new(rows, total, offset);
        let items: Vec<LoggedEvent> = page.items.into_iter().filter_map(|row| row.event).collect();
        match page.next_offset {
            Some(next) if items.is_empty() && query.after.is_some() => offset = Offset::new(next),
            next_offset => {
                return Ok(Page {
                    items,
                    total: page.total,
                    next_offset,
                });
            }
        }
    }
}

/// When the oldest Event [`recent`] can list was logged; `None` while there is none.
pub fn oldest_at(connection: &Connection) -> Result<Option<String>, StoreError> {
    let oldest = connection.query_row(
        &format!("SELECT min(happened_at) FROM event WHERE {SHOWN}"),
        [],
        |row| row.get(0),
    )?;
    Ok(oldest)
}

/// Oldest first: what a Sink reads to catch up. `None` reads from the start; an id the log
/// does not hold reads nothing. Empty only at the end of the log, so a reader never stalls
/// on a run of rows that do not decode.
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
    let mut from = after.cloned();
    loop {
        let rows = statement
            .query_map((&from, limit), read)?
            .collect::<Result<Vec<_>, _>>()?;
        let Some(last) = rows.last() else {
            return Ok(Vec::new());
        };
        from = Some(last.id.clone());
        let events: Vec<LoggedEvent> = rows.into_iter().filter_map(|row| row.event).collect();
        if !events.is_empty() {
            return Ok(events);
        }
    }
}

/// Who saved a Config item, and when.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigSaved {
    /// The Caller, as `config.updated` holds it.
    pub by: String,
    /// RFC 3339, UTC.
    pub at: String,
}

/// Who the newest update of config `file`, such as `profiles.yaml`, was by; `None` once Event
/// Retention pruned it.
pub fn config_updated_by(
    connection: &Connection,
    file: &str,
) -> Result<Option<String>, StoreError> {
    let by = connection
        .query_row(
            "SELECT json_extract(payload, '$.by') FROM event
             WHERE name = 'config.updated' AND json_extract(payload, '$.update.file') = ?1
             ORDER BY seq DESC LIMIT 1",
            [file],
            |row| row.get(0),
        )
        .optional()?;
    Ok(by)
}

/// Each item of Config `kind` by id, from the newest `config.updated` Event that changed it.
/// An item whose newest change deleted or reset it is left out, as is one whose Event Retention
/// pruned.
pub fn config_saved(
    connection: &Connection,
    kind: &str,
) -> Result<BTreeMap<String, ConfigSaved>, StoreError> {
    // SQLite's max() takes the bare columns from the row holding the maximum.
    let mut statement = connection.prepare(
        "SELECT json_extract(change.value, '$.id'), json_extract(change.value, '$.action'),
                json_extract(event.payload, '$.by'), event.happened_at, max(event.seq)
         FROM event, json_each(event.payload, '$.changes') AS change
         WHERE event.name = 'config.updated' AND json_extract(change.value, '$.kind') = ?1
         GROUP BY 1",
    )?;
    let rows = statement.query_map([kind], |row| {
        Ok((
            row.get::<_, String>(0)?,
            record::parsed::<ConfigAction>(row, 1)?,
            ConfigSaved {
                by: row.get(2)?,
                at: row.get(3)?,
            },
        ))
    })?;
    let mut saved = BTreeMap::new();
    for row in rows {
        let (id, action, by) = row?;
        match action {
            ConfigAction::Create | ConfigAction::Update => {
                saved.insert(id, by);
            }
            ConfigAction::Delete | ConfigAction::Reset => {}
        }
    }
    Ok(saved)
}

fn seq_of(connection: &Connection, id: &EventId) -> Result<i64, StoreError> {
    connection
        .query_row("SELECT seq FROM event WHERE id = ?1", [id], |row| {
            row.get(0)
        })
        .optional()?
        .ok_or_else(|| StoreError::NotFound(format!("event {id}")))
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

/// One row of the log; `event` is `None` when its payload does not decode.
struct Read {
    id: EventId,
    event: Option<LoggedEvent>,
}

/// Reads `id, happened_at, payload, name`. Every reader skips a payload that does not
/// decode, logged as an error, so one bad row breaks only itself.
fn read(row: &Row<'_>) -> rusqlite::Result<Read> {
    let id: EventId = row.get(0)?;
    let payload: String = row.get(2)?;
    let event = match serde_json::from_str::<Event>(&payload) {
        Ok(event) => event,
        Err(error) => {
            let name: String = row.get(3)?;
            tracing::error!(event_id = %id, %name, %error, "a logged event does not decode; skipped");
            return Ok(Read { id, event: None });
        }
    };
    let logged = LoggedEvent {
        id: id.clone(),
        happened_at: row.get(1)?,
        event,
    };
    Ok(Read {
        id,
        event: Some(logged),
    })
}

#[cfg(test)]
mod tests {
    use crate::id::{WantId, WarningId};
    use crate::{Kind, Scope, Title, Want, WantProgress, WantState, Warning, WarningKind};

    use super::*;

    fn skipped(by: &str) -> Event {
        Event::OnboardingSkipped { by: by.into() }
    }

    fn undecodable(connection: &Connection) {
        connection
            .execute(
                "INSERT INTO event (id, seq, name, payload)
                 VALUES (?1, (SELECT coalesce(max(seq), 0) + 1 FROM event), 'title.locked', ?2)",
                (EventId::generate(), r#"{"name":"title.locked","title":7}"#),
            )
            .unwrap();
    }

    #[test]
    fn a_row_that_does_not_decode_is_skipped_and_the_rest_read() {
        let connection = Connection::open_in_memory().unwrap();
        connection
            .execute_batch(include_str!("tables.sql"))
            .unwrap();
        let before = append(&connection, &skipped("user_a")).unwrap();
        undecodable(&connection);
        undecodable(&connection);
        let later = append(&connection, &skipped("user_b")).unwrap();

        let page = |offset: &str| Recent {
            offset: serde_json::from_str(offset).unwrap(),
            limit: 2,
            ..Recent::default()
        };
        let first = recent(&connection, &page("0")).unwrap();
        let ids: Vec<&EventId> = first.items.iter().map(|logged| &logged.id).collect();
        assert_eq!((ids, first.next_offset), (vec![&later.id], Some(2)));
        let second = recent(&connection, &page("2")).unwrap();
        let ids: Vec<&EventId> = second.items.iter().map(|logged| &logged.id).collect();
        assert_eq!((ids, second.next_offset), (vec![&before.id], None));

        let caught_up = after(&connection, Some(&before.id), 1).unwrap();
        assert_eq!(caught_up.len(), 1, "a sink reads past them");
        assert_eq!(caught_up[0].id, later.id);
        assert!(after(&connection, Some(&later.id), 1).unwrap().is_empty());

        let following = recent(
            &connection,
            &Recent {
                after: Some(before.id.clone()),
                limit: 2,
                ..Recent::default()
            },
        )
        .unwrap();
        let ids: Vec<&EventId> = following.items.iter().map(|logged| &logged.id).collect();
        assert_eq!(
            (ids, following.next_offset),
            (vec![&later.id], None),
            "a reader following `after` reads past a page of them"
        );
    }

    /// Counted, they would leave the Events tab asking for a next page that never comes.
    #[test]
    fn an_older_builds_names_are_neither_read_nor_counted() {
        let connection = Connection::open_in_memory().unwrap();
        connection
            .execute_batch(include_str!("tables.sql"))
            .unwrap();
        connection
            .execute(
                "INSERT INTO event (id, seq, happened_at, name, payload)
                 VALUES (?1, 1, '2026-12-01T00:00:00Z', 'want_added', '{\"name\":\"want_added\"}')",
                [EventId::generate()],
            )
            .unwrap();
        assert_eq!(oldest_at(&connection).unwrap(), None);
        let new = append(&connection, &skipped("user_a")).unwrap();
        let query = Recent {
            limit: 1,
            ..Recent::default()
        };
        let page = recent(&connection, &query).unwrap();
        let ids: Vec<&EventId> = page.items.iter().map(|logged| &logged.id).collect();
        assert_eq!(
            (ids, page.total, page.next_offset),
            (vec![&new.id], 1, None)
        );
        assert_eq!(oldest_at(&connection).unwrap(), Some(new.happened_at));
    }

    #[test]
    fn names_read_the_events_of_each_name_given() {
        let connection = Connection::open_in_memory().unwrap();
        connection
            .execute_batch(include_str!("tables.sql"))
            .unwrap();
        let skip = append(&connection, &skipped("user_a")).unwrap();
        let pruned = Event::HistoryPruned { events: 1, jobs: 0 };
        let pruned = append(&connection, &pruned).unwrap();
        append(
            &connection,
            &Event::SecretRemoved {
                by: "user_a".into(),
                secret: "s".into(),
            },
        )
        .unwrap();
        let query = Recent {
            names: vec!["onboarding.skipped".into(), "history.pruned".into()],
            limit: 10,
            ..Recent::default()
        };
        let page = recent(&connection, &query).unwrap();
        let ids: Vec<&EventId> = page.items.iter().map(|logged| &logged.id).collect();
        assert_eq!((ids, page.total), (vec![&pruned.id, &skip.id], 2));
    }

    fn title(name: &str) -> Title {
        Title {
            id: TitleId::generate(),
            ..Title::new(Kind::Film, name, None)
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
            media_path_id: None,
            metadata_source: None,
            indexer_id: None,
            client: None,
            want_id: None,
            parts: Vec::new(),
            paths: Vec::new(),
            reason: None,
            release_id: None,
            release_name: None,
            message: String::new(),
            answers: Vec::new(),
            raised_at: "2026-12-11T00:00:00Z".into(),
            dismissed: None,
            titles: Vec::new(),
            kept_apart: None,
            item: None,
        };
        [
            Event::TitleLocked {
                by: None,
                title: title.clone(),
            },
            Event::TitleRequestCanceled {
                by: "user_a".into(),
                automation: None,
                want,
            },
            Event::WarningClosed {
                warning,
                saved: None,
            },
        ]
    }

    /// `title` as a source describes it: every [`DESCRIBED`] field set.
    fn described(title: &Title) -> Title {
        use crate::plugin::{Rating, ShowStatus, ShowType};
        Title {
            year: Some(2021),
            poster: Some("https://image.example/p.jpg".into()),
            aliases: vec!["Other Name".into()],
            show_type: Some(ShowType::Scripted),
            status: Some(ShowStatus::Ended),
            genre: Some("Science Fiction".into()),
            rating: Rating::out_of_ten(7.8, 100),
            original_language: Some(crate::language::Language::English),
            premiere_year: Some(2020),
            ..title.clone()
        }
    }

    /// Every Title in `event`, wherever its kind keeps one.
    fn titles_in(event: &Event) -> Vec<Title> {
        let payload = serde_json::to_value(event).unwrap();
        let mut titles: Vec<Title> = ["/title", "/want/title", "/warning/title"]
            .iter()
            .filter_map(|at| payload.pointer(at))
            .chain(
                payload
                    .pointer("/warning/titles")
                    .into_iter()
                    .flat_map(|t| t.as_array().unwrap().iter()),
            )
            .map(|title| serde_json::from_value(title.clone()).unwrap())
            .collect();
        titles.sort_by(|a, b| a.name.cmp(&b.name));
        titles
    }

    #[test]
    fn an_event_keeps_a_titles_name_and_year_and_not_how_its_source_describes_it() {
        let connection = Connection::open_in_memory().unwrap();
        connection
            .execute_batch(include_str!("tables.sql"))
            .unwrap();
        let dune = title("Dune");
        let mut events = about(&described(&dune)).to_vec();
        let Event::WarningClosed { warning, .. } = &events[2] else {
            unreachable!()
        };
        let alien = title("Alien");
        let mut warning = warning.clone();
        warning.titles = vec![described(&alien)];
        events.push(Event::WarningRaised { warning });
        for event in &events {
            append(&connection, event).unwrap();
        }
        let read = after(&connection, None, 10).unwrap();
        assert_eq!(read.len(), 4);
        let named = |title: &Title| Title {
            year: Some(2021),
            ..title.clone()
        };
        for logged in &read[..3] {
            assert_eq!(titles_in(&logged.event), [named(&dune)]);
        }
        assert_eq!(titles_in(&read[3].event), [named(&alien), named(&dune)]);
    }

    fn ids(events: &[LoggedEvent]) -> Vec<&str> {
        events.iter().map(|logged| logged.id.as_str()).collect()
    }

    #[test]
    fn a_title_before_and_after_pick_their_events() {
        let connection = Connection::open_in_memory().unwrap();
        connection
            .execute_batch(include_str!("tables.sql"))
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

        let read = query(&|q| q.title_id = Some(dune.id.clone()));
        assert_eq!(read.total, 3);
        assert_eq!(ids(&read.items), [dunes[2], dunes[1], dunes[0]]);

        let read = query(&|q| {
            q.title_id = Some(dune.id.clone());
            q.before = Some(logged[4].id.clone());
        });
        assert_eq!(
            (ids(&read.items), read.total),
            (vec![dunes[1], dunes[0]], 2)
        );

        let read = query(&|q| q.after = Some(logged[3].id.clone()));
        assert_eq!(read.total, 2, "oldest first");
        assert_eq!(
            ids(&read.items),
            [logged[4].id.as_str(), logged[5].id.as_str()]
        );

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

    /// A reset or delete newer than a save drops the item.
    #[test]
    fn config_saved_leaves_out_an_item_last_deleted_or_reset() {
        let connection = Connection::open_in_memory().unwrap();
        connection
            .execute_batch(include_str!("tables.sql"))
            .unwrap();
        let applied = |id: &str, action: ConfigAction| Event::ConfigUpdated {
            by: "user_a".into(),
            changes: vec![crate::ConfigChange {
                kind: "profile".into(),
                id: crate::id::ConfigItemId::try_new(id).unwrap(),
                action,
                item: None,
                name: None,
                changed: None,
                values: Vec::new(),
            }],
            keys: Vec::new(),
            values: Vec::new(),
            update: None,
        };
        for (id, action) in [
            ("created", ConfigAction::Create),
            ("updated", ConfigAction::Update),
            ("reset", ConfigAction::Update),
            ("reset", ConfigAction::Reset),
            ("deleted", ConfigAction::Create),
            ("deleted", ConfigAction::Delete),
        ] {
            append(&connection, &applied(id, action)).unwrap();
        }
        let saved = config_saved(&connection, "profile").unwrap();
        assert_eq!(
            saved.keys().map(String::as_str).collect::<Vec<_>>(),
            ["created", "updated"]
        );
    }
}
