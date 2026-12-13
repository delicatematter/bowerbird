//! Feeds one Sink from the event log, in order, from a cursor kept in the store. The bus
//! only wakes the runner; the log is the source, so Events written just before a restart
//! still go out.

use std::time::Duration;

use bowerbird_core::id::EventId;
use bowerbird_core::{Event, EventBus, LoggedEvent, Nudge, date};
use bowerbird_store::{Store, StoreError, event_log, record};
use rusqlite::{Connection, OptionalExtension};

use crate::operations::SinkStatus;
use crate::sink::SinkName;
use crate::webhook_sink::Poster;

pub const TABLES: bowerbird_store::Tables = bowerbird_store::Tables {
    area: "events",
    sql: include_str!("../tables.sql"),
};

pub(crate) const BATCH: u32 = 100;
/// Catches Events another process wrote; this one's bus never hears of them.
pub(crate) const POLL: Duration = Duration::from_secs(10);
const MAX_BACKOFF: Duration = Duration::from_secs(300);

pub(crate) async fn run(
    store: Store,
    bus: EventBus,
    sink: Poster,
    mut cursor: Option<EventId>,
    attempts: u32,
) {
    let name = sink.name.clone();
    let mut wake = bus.subscribe();
    loop {
        // Drops wake-ups for Events the read below already covers.
        wake = wake.resubscribe();
        let batch = match store
            .call({
                let cursor = cursor.clone();
                move |connection| event_log::after(connection, cursor.as_ref(), BATCH)
            })
            .await
        {
            Ok(batch) => batch,
            Err(error) => {
                tracing::error!(sink = %name, %error, "reading the event log");
                tokio::time::sleep(POLL).await;
                continue;
            }
        };
        if batch.is_empty() {
            tokio::select! {
                _ = wake.recv() => {}
                () = tokio::time::sleep(POLL) => {}
            }
            continue;
        }
        for event in batch {
            let sent = match deliver(&sink, &event, attempts).await {
                Ok(()) => Some(Sent::default()),
                Err(reason) => {
                    failing(&store, &bus, &name, reason).await;
                    None
                }
            };
            cursor = Some(event.id.clone());
            save(&store, &bus, &name, &event.id, sent).await;
        }
    }
}

/// A Sink seen for the first time starts at the newest Event, not at the whole history.
/// `None`: before the first Event.
pub(crate) async fn cursor(store: &Store, sink: &SinkName) -> Result<Option<EventId>, StoreError> {
    let sink = sink.clone();
    store
        .call(move |connection| {
            let transaction = connection.transaction()?;
            if let Some(saved) = read(&transaction, &sink)? {
                return Ok(saved.cursor);
            }
            let newest = event_log::last_id(&transaction)?;
            write(
                &transaction,
                &SinkStatus {
                    kind: sink.kind.to_owned(),
                    id: sink.id,
                    cursor: newest.clone(),
                    failing: None,
                    failed_at: None,
                    sent_at: None,
                    fallback: None,
                },
            )?;
            transaction.commit()?;
            Ok(newest)
        })
        .await
}

/// So a Sink added again under the same id starts at the newest Event, not where the old
/// one stopped.
pub(crate) async fn forget(store: &Store, sink: &SinkName) -> Result<(), StoreError> {
    let sink = sink.clone();
    store
        .call(move |connection| {
            connection.execute(
                "DELETE FROM sink_cursor WHERE kind = ?1 AND id = ?2",
                (sink.kind, &sink.id),
            )?;
            Ok(())
        })
        .await
}

fn read(connection: &Connection, sink: &SinkName) -> Result<Option<SinkStatus>, StoreError> {
    connection
        .query_row(
            "SELECT body FROM sink_cursor WHERE kind = ?1 AND id = ?2",
            (sink.kind, &sink.id),
            |row| row.get::<_, String>(0),
        )
        .optional()?
        .map(|body| record::decode("sink_cursor", &sink.to_string(), &body))
        .transpose()
}

fn write(connection: &Connection, status: &SinkStatus) -> Result<(), StoreError> {
    connection.execute(
        "INSERT INTO sink_cursor (kind, id, body) VALUES (?1, ?2, ?3)
         ON CONFLICT (kind, id) DO UPDATE SET body = excluded.body",
        (&status.kind, &status.id, record::encode(status)?),
    )?;
    Ok(())
}

/// Every Sink's status, by kind and id.
pub(crate) fn all(connection: &Connection) -> Result<Vec<SinkStatus>, StoreError> {
    let mut statement =
        connection.prepare("SELECT kind || '/' || id, body FROM sink_cursor ORDER BY kind, id")?;
    let rows = statement
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    rows.iter()
        .map(|(name, body)| record::decode("sink_cursor", name, body))
        .collect()
}

/// A send that worked.
#[derive(Debug, Default)]
pub(crate) struct Sent {
    /// Why it refreshed the whole library instead of what changed.
    pub fallback: Option<String>,
}

/// Moves the Sink's cursor; with `sent`, also clears its failure. A failed write is only
/// logged: the next save covers it, and at worst a restart resends.
pub(crate) async fn save(
    store: &Store,
    bus: &EventBus,
    sink: &SinkName,
    cursor: &EventId,
    sent: Option<Sent>,
) {
    let (name, cursor) = (sink.clone(), cursor.clone());
    let changed = store
        .call(move |connection| {
            let transaction = connection.transaction()?;
            // A Sink forgotten while it sent: its late save is dropped.
            let Some(mut status) = read(&transaction, &name)? else {
                return Ok(false);
            };
            status.cursor = Some(cursor);
            let changed = match sent {
                Some(sent) => {
                    let changed = status.failing.is_some() || status.fallback != sent.fallback;
                    status.failing = None;
                    status.failed_at = None;
                    status.fallback = sent.fallback;
                    status.sent_at = Some(date::timestamp(date::now_seconds()));
                    changed
                }
                None => false,
            };
            write(&transaction, &status)?;
            transaction.commit()?;
            Ok(changed)
        })
        .await;
    match changed {
        Ok(true) => bus.nudge(Nudge::Sink {
            kind: sink.kind.to_owned(),
            id: sink.id.clone(),
        }),
        Ok(false) => {}
        Err(error) => tracing::warn!(%sink, %error, "saving the sink cursor"),
    }
}

/// Marks the Sink failing. `sink_failing` is logged only for a new reason, so a receiver
/// down for a day is one Event, not one per try.
pub(crate) async fn failing(store: &Store, bus: &EventBus, sink: &SinkName, reason: String) {
    let name = sink.clone();
    let logged = store
        .call(move |connection| {
            let transaction = connection.transaction()?;
            if let Some(mut status) = read(&transaction, &name)? {
                if status.failing.as_deref() == Some(reason.as_str()) {
                    return Ok(None);
                }
                status.failing = Some(reason.clone());
                status
                    .failed_at
                    .get_or_insert_with(|| date::timestamp(date::now_seconds()));
                write(&transaction, &status)?;
            }
            let event = Event::SinkFailing {
                kind: name.kind.to_owned(),
                id: name.id,
                reason,
            };
            let logged = event_log::append(&transaction, &event)?;
            transaction.commit()?;
            Ok(Some(logged))
        })
        .await;
    match logged {
        Ok(Some(logged)) => bus.publish(logged),
        Ok(None) => {}
        Err(error) => tracing::warn!(%sink, %error, "recording a sink failure"),
    }
}

/// Gives up after `attempts`, or at once on a permanent failure: one bad Event must not
/// hold back every later one. `Err` is why it gave up.
async fn deliver(sink: &Poster, event: &LoggedEvent, attempts: u32) -> Result<(), String> {
    let mut backoff = Duration::from_secs(1);
    let mut attempt = 1;
    loop {
        let error = match sink.post(event).await {
            Ok(()) => return Ok(()),
            Err(error) => error,
        };
        if error.is_permanent() || attempt >= attempts {
            tracing::error!(
                sink = %sink.name,
                event_id = %event.id,
                event = event.event.name(),
                attempt,
                %error,
                "Event not delivered; skipping it"
            );
            return Err(error.to_string());
        }
        tracing::warn!(sink = %sink.name, event_id = %event.id, attempt, %error, "retrying");
        tokio::time::sleep(backoff).await;
        backoff = (backoff * 2).min(MAX_BACKOFF);
        attempt += 1;
    }
}

#[cfg(test)]
mod tests {
    use bowerbird_core::id::ConfigItemId;
    use bowerbird_store::testing;

    use super::*;

    /// store.md, "Every kind's older rows are read in their own area". `sink_list`'s read is the only
    /// one that takes a stored kind; `read` takes a running Sink's.
    #[tokio::test]
    async fn reads_every_sink_cursor() {
        let dir = tempfile::tempdir().unwrap();
        let store = testing::kept_state_all(&dir).await.unwrap();
        let (read, rows) = store
            .call(|c| {
                let rows: u32 =
                    c.query_row("SELECT count(*) FROM sink_cursor", [], |row| row.get(0))?;
                Ok((all(c)?.len(), rows as usize))
            })
            .await
            .unwrap();
        assert_eq!(read, rows, "sink_list");
    }

    #[tokio::test]
    async fn a_sink_cursor_survives_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bowerbird.db");
        let bus = EventBus::default();
        let name = SinkName {
            kind: "webhook_sink",
            id: ConfigItemId::try_new("hook").unwrap(),
        };
        let store = Store::new(path.clone(), &[crate::TABLES]);
        assert_eq!(cursor(&store, &name).await.unwrap(), None);
        failing(&store, &bus, &name, "down".into()).await;
        let last = store
            .call(|c| event_log::last_id(c))
            .await
            .unwrap()
            .unwrap();
        let sent = Sent {
            fallback: Some("too_many_folders".into()),
        };
        save(&store, &bus, &name, &last, Some(sent)).await;
        drop(store);

        let store = Store::new(path, &[crate::TABLES]);
        assert_eq!(cursor(&store, &name).await.unwrap(), Some(last.clone()));
        let sinks = store.call(|c| all(c)).await.unwrap();
        let [sink] = sinks.as_slice() else {
            panic!("{sinks:?}")
        };
        assert_eq!(sink.cursor, Some(last));
        assert_eq!(sink.failing, None);
        assert_eq!(sink.failed_at, None);
        assert_eq!(sink.fallback.as_deref(), Some("too_many_folders"));
        assert!(sink.sent_at.is_some());
    }
}
