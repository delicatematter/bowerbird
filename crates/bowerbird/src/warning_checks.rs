//! What the checks that keep a Warning true share.

use bowerbird_core::store::{Store, StoreError};
use bowerbird_core::{Event, EventBus, LoggedEvent};
use rusqlite::Connection;
use tokio::sync::broadcast::error::RecvError;

/// Runs `check` now and after each Config save. A failed check is logged: it must not stop the
/// start. Subscribes first, so a save during the first check is checked again.
pub(crate) async fn check_each_save<Checked>(
    bus: &EventBus,
    what: &'static str,
    check: impl Fn() -> Checked + Send + 'static,
) where
    Checked: Future<Output = anyhow::Result<()>> + Send,
{
    let mut events = bus.subscribe();
    if let Err(error) = check().await {
        tracing::warn!(%error, "checking {what}");
    }
    tokio::spawn(async move {
        loop {
            match events.recv().await {
                Ok(logged) if !matches!(logged.event, Event::ConfigUpdated { .. }) => {}
                Ok(_) | Err(RecvError::Lagged(_)) => {
                    if let Err(error) = check().await {
                        tracing::warn!(%error, "checking {what}");
                    }
                }
                Err(RecvError::Closed) => break,
            }
        }
    });
}

/// Runs `write` in one transaction, then publishes what it logged.
pub(crate) async fn store_and_publish(
    store: &Store,
    bus: &EventBus,
    write: impl FnOnce(&Connection) -> Result<Vec<LoggedEvent>, StoreError> + Send + 'static,
) -> anyhow::Result<()> {
    let logged = store
        .call(move |connection| {
            let transaction = connection.transaction()?;
            let logged = write(&transaction)?;
            transaction.commit()?;
            Ok(logged)
        })
        .await?;
    for event in logged {
        bus.publish(event);
    }
    Ok(())
}
