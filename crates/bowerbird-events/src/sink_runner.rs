//! Feeds one Sink from the event log, in order, from a cursor kept in the store. The bus
//! only wakes the runner; the log is the source, so Events written while `serve` was
//! down, or by a CLI process, still go out.

use std::time::Duration;

use bowerbird_core::id::EventId;
use bowerbird_core::{Event, EventBus, LoggedEvent, Nudge};
use bowerbird_store::{Store, StoreError, event_log};
use rusqlite::OptionalExtension;

use crate::sink::SinkName;
use crate::webhook_sink::Poster;

pub const MIGRATIONS: bowerbird_store::Migrations = bowerbird_store::Migrations {
    area: "events",
    steps: &[include_str!("../migrations/0001_sink_cursor.sql")],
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
            let saved: Option<Option<EventId>> = connection
                .query_row(
                    "SELECT event_id FROM sink_cursor WHERE kind = ?1 AND id = ?2",
                    (sink.kind, &sink.id),
                    |row| row.get(0),
                )
                .optional()?;
            if let Some(saved) = saved {
                return Ok(saved);
            }
            let newest = event_log::last_id(connection)?;
            connection.execute(
                "INSERT INTO sink_cursor (kind, id, event_id) VALUES (?1, ?2, ?3)",
                (sink.kind, &sink.id, &newest),
            )?;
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
            let Some(sent) = sent else {
                connection.execute(
                    "UPDATE sink_cursor SET event_id = ?3 WHERE kind = ?1 AND id = ?2",
                    (name.kind, &name.id, &cursor),
                )?;
                return Ok(false);
            };
            let changed: bool = connection
                .query_row(
                    "SELECT failing IS NOT NULL OR fallback IS NOT ?3 FROM sink_cursor
                     WHERE kind = ?1 AND id = ?2",
                    (name.kind, &name.id, &sent.fallback),
                    |row| row.get(0),
                )
                .optional()?
                .unwrap_or(false);
            connection.execute(
                "UPDATE sink_cursor SET event_id = ?3, failing = NULL, failed_at = NULL,
                     fallback = ?4, sent_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
                 WHERE kind = ?1 AND id = ?2",
                (name.kind, &name.id, &cursor, &sent.fallback),
            )?;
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
            let before: Option<String> = transaction
                .query_row(
                    "SELECT failing FROM sink_cursor WHERE kind = ?1 AND id = ?2",
                    (name.kind, &name.id),
                    |row| row.get(0),
                )
                .optional()?
                .flatten();
            if before.as_deref() == Some(reason.as_str()) {
                return Ok(None);
            }
            transaction.execute(
                "UPDATE sink_cursor SET failing = ?3,
                     failed_at = coalesce(failed_at, strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
                 WHERE kind = ?1 AND id = ?2",
                (name.kind, &name.id, &reason),
            )?;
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
