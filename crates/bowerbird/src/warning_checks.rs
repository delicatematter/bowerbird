//! What the checks that keep a Warning true share.

use bowerbird_core::Event;
use bowerbird_core::store::{Store, StoreError};
use rusqlite::Connection;

/// Runs `check` now and after each Config save. A failed check is logged: it must not stop the
/// start. Listens first, so a save during the first check is checked again.
pub(crate) async fn check_each_save<Checked>(
    store: &Store,
    what: &'static str,
    check: impl Fn() -> Checked + Send + 'static,
) where
    Checked: Future<Output = anyhow::Result<()>> + Send,
{
    let mut saves = (store.bus()).listen(|event| matches!(event, Event::ConfigUpdated { .. }));
    if let Err(error) = check().await {
        tracing::warn!(%error, "checking {what}");
    }
    tokio::spawn(async move {
        while saves.heard().await.is_some() {
            if let Err(error) = check().await {
                tracing::warn!(%error, "checking {what}");
            }
        }
    });
}

/// Runs `write` in one transaction.
pub(crate) async fn in_transaction(
    store: &Store,
    write: impl FnOnce(&Connection) -> Result<(), StoreError> + Send + 'static,
) -> anyhow::Result<()> {
    store
        .call(move |connection| {
            let transaction = connection.transaction()?;
            write(&transaction)?;
            Ok(transaction.commit()?)
        })
        .await?;
    Ok(())
}
