//! Keeps the Warnings about Config items true: one that is off, and a field that a person and a
//! new version both changed.

use bowerbird_config::config::{Config, FailedItem, Items};
use bowerbird_core::store::{Store, StoreError};
use bowerbird_core::{Event, ValidationError, WarningItem};
use bowerbird_titles::warning::{self, AboutItem};
use rusqlite::Connection;

use crate::warning_checks;

#[derive(Clone)]
pub(crate) struct ConfigWarnings {
    pub(crate) config: Config,
    pub(crate) store: Store,
}

impl ConfigWarnings {
    async fn check(&self) -> anyhow::Result<()> {
        let config = self.config.clone();
        warning_checks::in_transaction(&self.store, move |connection| {
            keep(connection, &config, &config.failed(), Vec::new())
        })
        .await
    }

    /// Checks after each save. The start itself stored what it found.
    pub(crate) fn start(self) {
        let mut saves =
            (self.store.bus()).listen(|event| matches!(event, Event::ConfigUpdated { .. }));
        tokio::spawn(async move {
            while saves.heard().await.is_some() {
                if let Err(error) = self.check().await {
                    tracing::warn!(%error, "checking the config items");
                }
            }
        });
    }
}

/// `off` are the items off now, and `conflicts` what an update just found.
pub(crate) fn keep(
    connection: &Connection,
    config: &Config,
    off: &[FailedItem],
    conflicts: Vec<AboutItem>,
) -> Result<(), StoreError> {
    let off: Vec<AboutItem> = (off.iter())
        .map(|failed| AboutItem {
            item: WarningItem {
                kind: failed.kind.to_owned(),
                id: failed.id.clone(),
                name: failed.name.clone(),
                field: None,
            },
            reason: (failed.errors.iter().map(says).collect::<Vec<_>>()).join("; "),
        })
        .collect();
    warning::items_off(connection, &off)?;
    warning::update_conflicts(connection, conflicts, |item| {
        let field = item.field.as_deref().unwrap_or_default();
        (config.files().differing(&item.kind, &item.id, field)).is_some()
    })
}

/// `error` with its field.
pub(crate) fn says(error: &ValidationError) -> String {
    match error.field.as_str() {
        "" => error.message.clone(),
        field => format!("{field}: {}", error.message),
    }
}

/// The name of item `id`, or its id.
pub(crate) fn name(items: &Items, id: &str) -> String {
    let name = items.get(id).and_then(|item| item["name"].as_str());
    name.unwrap_or(id).to_owned()
}
