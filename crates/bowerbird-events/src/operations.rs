use std::collections::BTreeMap;

use bowerbird_auth::caller_names;
use bowerbird_core::id::{ConfigItemId, EventId};
use bowerbird_core::{
    CallContext, Limit, LoggedEvent, NoInput, Offset, Operation, OperationError, Page, Registry,
    RegistryError,
};
use bowerbird_store::{Store, event_log};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub fn register(registry: &mut Registry, store: &Store) -> Result<(), RegistryError> {
    registry.register(EventList {
        store: store.clone(),
    })?;
    registry.register(SinkList {
        store: store.clone(),
    })?;
    Ok(())
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EventListInput {
    /// Only Events with this name, e.g. `want_added`.
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub offset: Offset,
    #[serde(default)]
    pub limit: Limit,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct EventListOutput {
    #[serde(flatten)]
    pub page: Page<LoggedEvent>,
    /// The name of each User and Token an Event's `by` holds: a User's display name, else
    /// their email; a Token's name. A removed one is absent.
    pub callers: BTreeMap<String, String>,
}

pub struct EventList {
    store: Store,
}

impl Operation for EventList {
    const NAME: &'static str = "event_list";
    const DESCRIPTION: &'static str = "List recent Events from the event log, newest first.";
    const READ_ONLY: bool = true;
    type Input = EventListInput;
    type Output = EventListOutput;

    async fn call(
        &self,
        _: CallContext,
        input: EventListInput,
    ) -> Result<EventListOutput, OperationError> {
        let query = event_log::Recent {
            name: input.name,
            offset: input.offset.get(),
            limit: input.limit.get(),
        };
        let (events, total, callers) = self
            .store
            .call(move |connection| {
                let (events, total) = event_log::recent(connection, &query)?;
                let callers = caller_names(connection, events.iter().filter_map(|e| e.event.by()))?;
                Ok((events, total, callers))
            })
            .await?;
        Ok(EventListOutput {
            page: Page::new(events, total, input.offset),
            callers,
        })
    }
}

/// A Sink `serve` runs, and how its sending goes.
#[derive(Debug, Serialize, JsonSchema)]
pub struct SinkStatus {
    /// The Sink's Config kind, e.g. `jellyfin_sink`.
    pub kind: String,
    pub id: ConfigItemId,
    /// The last Event it is done with.
    pub cursor: Option<EventId>,
    /// Why it cannot send; none while it can. A webhook sink skips the Event it failed
    /// on, a Jellyfin sink tries again with growing waits.
    pub failing: Option<String>,
    /// RFC 3339, UTC.
    pub failed_at: Option<String>,
    /// RFC 3339, UTC: the last send that worked.
    pub sent_at: Option<String>,
    /// Why the last announce refreshed Jellyfin's whole library instead of the folders
    /// that changed: the status code it refused the folder refresh with, or
    /// `too_many_folders`.
    pub fallback: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct SinkListOutput {
    pub sinks: Vec<SinkStatus>,
}

pub struct SinkList {
    store: Store,
}

impl Operation for SinkList {
    const NAME: &'static str = "sink_list";
    const DESCRIPTION: &'static str = "List the Sinks serve runs: where each is in the event log, whether it is failing and why, and its last send.";
    const READ_ONLY: bool = true;
    type Input = NoInput;
    type Output = SinkListOutput;

    async fn call(&self, _: CallContext, _: NoInput) -> Result<SinkListOutput, OperationError> {
        let sinks = self
            .store
            .call(|connection| {
                let mut statement = connection.prepare(
                    "SELECT kind, id, event_id, failing, failed_at, sent_at, fallback
                     FROM sink_cursor ORDER BY kind, id",
                )?;
                let rows = statement.query_map([], |row| {
                    Ok(SinkStatus {
                        kind: row.get(0)?,
                        id: row.get(1)?,
                        cursor: row.get(2)?,
                        failing: row.get(3)?,
                        failed_at: row.get(4)?,
                        sent_at: row.get(5)?,
                        fallback: row.get(6)?,
                    })
                })?;
                Ok(rows.collect::<Result<Vec<_>, _>>()?)
            })
            .await?;
        Ok(SinkListOutput { sinks })
    }
}
