//! The write the checks that keep a Warning true share.

use bowerbird_core::store::{Store, StoreError};
use bowerbird_core::{EventBus, LoggedEvent};
use rusqlite::Connection;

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
