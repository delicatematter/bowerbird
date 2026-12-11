use bowerbird_core::id::EventId;
use bowerbird_core::{
    CallContext, ErrorKind, LoggedEvent, Operation, OperationError, Registry, RegistryError,
};
use bowerbird_store::{Store, event_log};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

const MAX_LIMIT: u32 = 500;

pub fn register(registry: &mut Registry, store: &Store) -> Result<(), RegistryError> {
    registry.register(EventList {
        store: store.clone(),
    })?;
    Ok(())
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EventListInput {
    /// Only Events older than this id; pass the last id of a page to get the next.
    #[serde(default)]
    pub before: Option<EventId>,
    /// Only Events with this name, e.g. `want_added`.
    #[serde(default)]
    pub name: Option<String>,
    /// At most this many, up to 500. Default 50.
    #[serde(default = "default_limit")]
    pub limit: u32,
}

fn default_limit() -> u32 {
    50
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct EventListOutput {
    pub events: Vec<LoggedEvent>,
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
        if input.limit == 0 || input.limit > MAX_LIMIT {
            return Err(OperationError::new(
                ErrorKind::InvalidInput,
                format!("limit must be 1 to {MAX_LIMIT}"),
            ));
        }
        let query = event_log::Recent {
            before: input.before,
            name: input.name,
            limit: input.limit,
        };
        let events = self
            .store
            .call(move |connection| event_log::recent(connection, &query))
            .await?;
        Ok(EventListOutput { events })
    }
}
