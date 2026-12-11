//! Feeds one Sink from the event log, in order, from a cursor kept in the store. The bus
//! only wakes the runner; the log is the source, so Events written while `serve` was
//! down, or by a CLI process, still go out.

use std::sync::Arc;
use std::time::Duration;

use bowerbird_core::id::EventId;
use bowerbird_core::{EventBus, LoggedEvent};
use bowerbird_store::{Store, StoreError, event_log};
use rusqlite::OptionalExtension;

use crate::sink::Sink;

pub const MIGRATIONS: bowerbird_store::Migrations = bowerbird_store::Migrations {
    area: "events",
    steps: &[include_str!("../migrations/0001_sink_cursor.sql")],
};

const BATCH: u32 = 100;
/// Catches Events another process wrote; this one's bus never hears of them.
const POLL: Duration = Duration::from_secs(10);
const MAX_BACKOFF: Duration = Duration::from_secs(300);

pub(crate) async fn run(
    store: Store,
    bus: EventBus,
    sink: Arc<dyn Sink>,
    mut cursor: Option<EventId>,
    attempts: u32,
) {
    let name = sink.name().to_owned();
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
            deliver(sink.as_ref(), &event, attempts).await;
            cursor = Some(event.id.clone());
            if let Err(error) = save(&store, &name, &event.id).await {
                // The next save covers this one; at worst a restart resends.
                tracing::warn!(sink = %name, %error, "saving the sink cursor");
            }
        }
    }
}

/// A Sink seen for the first time starts at the newest Event, not at the whole history.
/// `None`: before the first Event.
pub(crate) async fn cursor(store: &Store, id: &str) -> Result<Option<EventId>, StoreError> {
    let id = id.to_owned();
    store
        .call(move |connection| {
            let saved: Option<Option<EventId>> = connection
                .query_row(
                    "SELECT event_id FROM sink_cursor WHERE sink = ?1",
                    [&id],
                    |row| row.get(0),
                )
                .optional()?;
            if let Some(saved) = saved {
                return Ok(saved);
            }
            let newest = event_log::last_id(connection)?;
            connection.execute(
                "INSERT INTO sink_cursor (sink, event_id) VALUES (?1, ?2)",
                (&id, &newest),
            )?;
            Ok(newest)
        })
        .await
}

/// So a Sink added again under the same id starts at the newest Event, not where the old
/// one stopped.
pub(crate) async fn forget(store: &Store, id: &str) -> Result<(), StoreError> {
    let id = id.to_owned();
    store
        .call(move |connection| {
            connection.execute("DELETE FROM sink_cursor WHERE sink = ?1", [&id])?;
            Ok(())
        })
        .await
}

async fn save(store: &Store, id: &str, cursor: &EventId) -> Result<(), StoreError> {
    let id = id.to_owned();
    let cursor = cursor.clone();
    store
        .call(move |connection| {
            connection.execute(
                "UPDATE sink_cursor SET event_id = ?2 WHERE sink = ?1",
                (&id, &cursor),
            )?;
            Ok(())
        })
        .await
}

/// Gives up after `attempts`, or at once on a permanent failure: one bad Event must not
/// hold back every later one.
async fn deliver(sink: &dyn Sink, event: &LoggedEvent, attempts: u32) {
    let mut backoff = Duration::from_secs(1);
    for attempt in 1..=attempts.max(1) {
        let error = match sink.send(event).await {
            Ok(()) => return,
            Err(error) => error,
        };
        if error.is_permanent() || attempt >= attempts {
            tracing::error!(
                sink = sink.name(),
                event_id = %event.id,
                event = event.event.name(),
                attempt,
                %error,
                "Event not delivered; skipping it"
            );
            return;
        }
        tracing::warn!(sink = sink.name(), event_id = %event.id, attempt, %error, "retrying");
        tokio::time::sleep(backoff).await;
        backoff = (backoff * 2).min(MAX_BACKOFF);
    }
}
