//! One `unknown_key` Warning per Secret field the environment sets (#2700): a start leaves the
//! value out, and a person sees it. Any other name Bowerbird does not know refuses the start.

use std::collections::BTreeSet;
use std::sync::Arc;

use bowerbird_core::EventBus;
use bowerbird_core::store::Store;
use bowerbird_settings::SavedSettings;

#[derive(Clone)]
pub(crate) struct SecretsInEnvironment {
    pub(crate) saved: Arc<SavedSettings>,
    pub(crate) store: Store,
    pub(crate) bus: EventBus,
}

impl SecretsInEnvironment {
    /// Raises one for each found and closes each no longer found, one an older build raised
    /// for a file's key included.
    async fn check(&self) -> anyhow::Result<()> {
        let found: BTreeSet<String> = (self.saved.running().secrets_in_environment.keys())
            .map(|key| format!("environment: {key}"))
            .collect();
        let logged = (self.store)
            .call(move |connection| {
                let transaction = connection.transaction()?;
                let logged = bowerbird_wants::warning::unknown_keys(&transaction, &found)?;
                transaction.commit()?;
                Ok(logged)
            })
            .await?;
        for event in logged {
            self.bus.publish(event);
        }
        Ok(())
    }

    /// A failed check is logged: it must not stop the start.
    pub(crate) async fn start(self) {
        if let Err(error) = self.check().await {
            tracing::warn!(%error, "checking for Secrets in the environment");
        }
    }
}
