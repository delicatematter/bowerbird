//! One `unknown_key` Warning per Secret field a start left out, by key alone: one the environment
//! sets (#2700), or one in `settings.yaml` holding no Secret's name, most likely a value typed in
//! (invariant 6). Any other name Bowerbird does not know refuses the start.

use std::collections::BTreeSet;
use std::sync::Arc;

use bowerbird_core::EventBus;
use bowerbird_core::store::Store;
use bowerbird_settings::{SETTINGS_FILE, SavedSettings};

#[derive(Clone)]
pub(crate) struct SecretsLeftOut {
    pub(crate) saved: Arc<SavedSettings>,
    pub(crate) store: Store,
    pub(crate) bus: EventBus,
}

impl SecretsLeftOut {
    /// Raises one for each found and closes each no longer found, one an older build raised
    /// for a file's key included.
    async fn check(&self) -> anyhow::Result<()> {
        let running = self.saved.running();
        let environment =
            (running.secrets_in_environment.keys()).map(|key| format!("environment: {key}"));
        let file = (running.not_secret_names.keys()).map(|key| format!("{SETTINGS_FILE}: {key}"));
        let found: BTreeSet<String> = environment.chain(file).collect();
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
            tracing::warn!(%error, "checking for Secrets left out");
        }
    }
}
