//! One `unknown_key` Warning per Secret field the environment sets, by key alone. A value
//! typed into `settings.yaml` by hand is left out without a word: nobody edits that file. Any
//! other name Bowerbird does not know refuses the start.

use std::collections::BTreeSet;
use std::sync::Arc;

use bowerbird_core::EventBus;
use bowerbird_core::store::Store;
use bowerbird_settings::SavedSettings;
use bowerbird_wants::warning;

use crate::warning_checks;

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
        let found: BTreeSet<String> = (running.secrets_in_environment.keys())
            .map(|key| format!("environment: {key}"))
            .collect();
        warning_checks::store_and_publish(&self.store, &self.bus, move |c| {
            warning::unknown_keys(c, &found)
        })
        .await
    }

    /// A failed check is logged: it must not stop the start.
    pub(crate) async fn start(self) {
        if let Err(error) = self.check().await {
            tracing::warn!(%error, "checking for Secrets left out");
        }
    }
}
