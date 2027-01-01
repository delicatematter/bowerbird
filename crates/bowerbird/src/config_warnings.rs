//! Keeps the Warnings about Config items true: one that is off, and a field that a person and a
//! new version both changed.

use bowerbird_core::store::{Store, StoreError};
use bowerbird_core::{Event, EventBus, LoggedEvent, ValidationError, WarningItem};
use bowerbird_settings::config::{Config, FailedItem, Items};
use bowerbird_wants::warning::{self, AboutItem};
use rusqlite::Connection;
use tokio::sync::broadcast::error::RecvError;

use crate::warning_checks;

#[derive(Clone)]
pub(crate) struct ConfigWarnings {
    pub(crate) config: Config,
    pub(crate) store: Store,
    pub(crate) bus: EventBus,
}

impl ConfigWarnings {
    async fn check(&self) -> anyhow::Result<()> {
        let config = self.config.clone();
        warning_checks::store_and_publish(&self.store, &self.bus, move |connection| {
            keep(connection, &config, &config.failed(), Vec::new())
        })
        .await
    }

    /// Checks after each save. The start itself stored what it found.
    pub(crate) fn start(self) {
        let mut events = self.bus.subscribe();
        tokio::spawn(async move {
            loop {
                match events.recv().await {
                    Ok(logged) if !matches!(logged.event, Event::ConfigUpdated { .. }) => {}
                    Ok(_) | Err(RecvError::Lagged(_)) => {
                        if let Err(error) = self.check().await {
                            tracing::warn!(%error, "checking the config items");
                        }
                    }
                    Err(RecvError::Closed) => break,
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
) -> Result<Vec<LoggedEvent>, StoreError> {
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
    let mut logged = warning::items_off(connection, &off)?;
    logged.extend(warning::update_conflicts(connection, conflicts, |item| {
        let field = item.field.as_deref().unwrap_or_default();
        (config.files().differing(&item.kind, &item.id, field)).is_some()
    })?);
    Ok(logged)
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
