use std::collections::BTreeMap;
use std::sync::Arc;

use bowerbird_auth::{CallerName, caller_names};
use bowerbird_core::id::{ConfigItemId, EventId, JellyfinSinkId, PlexServerId, TitleId};
use bowerbird_core::store::{Store, event_log};
use bowerbird_core::{
    CallContext, Limit, LoggedEvent, NoInput, Offset, Operation, OperationError, Page, Reached,
    Registry, RegistryError, date,
};
use bowerbird_http::HttpClient;
use bowerbird_secrets::Secrets;
use bowerbird_settings::config::KindReceiver;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::events::jellyfin_sink::{Jellyfin, JellyfinSink};
use crate::events::outlets::Outlets;
use crate::events::plex::{Plex, PlexServer};
use crate::events::sink::SinkName;
use crate::events::sink_runner;

pub fn register(
    registry: &mut Registry,
    store: &Store,
    outlets: &Outlets,
) -> Result<(), RegistryError> {
    registry.register(EventList {
        store: store.clone(),
    })?;
    registry.register(SinkList {
        store: store.clone(),
    })?;
    registry.register(JellyfinTest {
        sinks: outlets.jellyfin_sinks.clone(),
        http: outlets.runner.http.clone(),
        secrets: outlets.runner.secrets.clone(),
    })?;
    registry.register(PlexTest {
        servers: outlets.plex_servers.clone(),
        http: outlets.runner.http.clone(),
        secrets: outlets.runner.secrets.clone(),
    })?;
    Ok(())
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EventListInput {
    /// Only Events with one of these names, e.g. `["want_added"]`; empty for every name.
    #[serde(default)]
    pub names: Vec<String>,
    /// Only Events about this Title: its Wants, Jobs, Warnings, Tags and changes.
    #[serde(default)]
    pub title_id: Option<TitleId>,
    /// Only Events logged before this one. To page back, pass the last Event of a page;
    /// unlike `offset`, Events logged meanwhile do not shift it.
    #[serde(default)]
    pub before: Option<EventId>,
    /// Only Events logged after this one, oldest first: what happened since an Event
    /// already read. Pass the last Event of a page to read on.
    #[serde(default)]
    pub after: Option<EventId>,
    /// Oldest first, from the oldest Event kept: where a reader of every Event starts.
    #[serde(default)]
    pub oldest_first: bool,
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
    /// their email; a Token's name, `removed` once it is revoked or expired. A removed User,
    /// and their Tokens, keep their names, `removed`.
    pub callers: BTreeMap<String, CallerName>,
    /// RFC 3339, UTC: when the oldest Event kept was logged. Absent while the log is empty.
    pub oldest_at: Option<String>,
}

pub struct EventList {
    store: Store,
}

impl Operation for EventList {
    const NAME: &'static str = "event_list";
    const DESCRIPTION: &'static str = "List Events from the event log, newest first, or \
        oldest first with `oldest_first` or `after` an Event. To read every Event once, in \
        order: start with `oldest_first`, then pass the last Event read as `after`, across \
        restarts too; an empty page means nothing new yet. Filter by names and Title \
        (`title_id`); page back with `before`, the last Event read. `callers` names each \
        `by`, a removed User or Token too. An Event id the log no longer holds (Retention \
        pruned it) is not_found: a reader of every Event starts again with `oldest_first`.";
    const READ_ONLY: bool = true;
    type Input = EventListInput;
    type Output = EventListOutput;

    async fn call(
        &self,
        _: CallContext,
        input: EventListInput,
    ) -> Result<EventListOutput, OperationError> {
        let query = event_log::Recent {
            names: input.names,
            title_id: input.title_id,
            before: input.before,
            after: input.after,
            oldest_first: input.oldest_first,
            offset: input.offset,
            limit: input.limit.get(),
        };
        let (page, callers, oldest_at) = self
            .store
            .call(move |connection| {
                let page = event_log::recent(connection, &query)?;
                let by = page.items.iter().filter_map(|e| e.event.by());
                let callers = caller_names(connection, date::now_seconds(), by)?;
                Ok((page, callers, event_log::oldest_at(connection)?))
            })
            .await?;
        Ok(EventListOutput {
            page,
            callers,
            oldest_at,
        })
    }
}

/// A Sink `serve` runs, and how its sending goes.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct SinkStatus {
    /// The Sink's Config kind, e.g. `jellyfin_sink`.
    pub kind: String,
    pub id: ConfigItemId,
    /// The last Event it is done with.
    pub cursor: Option<EventId>,
    /// Why it cannot send; none while it can. It tries again with growing waits.
    pub failing: Option<String>,
    /// RFC 3339, UTC.
    pub failed_at: Option<String>,
    /// RFC 3339, UTC: the last send that worked.
    pub sent_at: Option<String>,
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
            .call(|connection| sink_runner::all(connection))
            .await?;
        Ok(SinkListOutput { sinks })
    }
}

/// Each Jellyfin sink's answer, by id; null while its key Secret is unset.
#[derive(Debug, Serialize, JsonSchema)]
pub struct JellyfinTestOutput {
    pub sinks: BTreeMap<JellyfinSinkId, Option<Reached>>,
}

struct JellyfinTest {
    sinks: KindReceiver<JellyfinSink>,
    http: HttpClient,
    secrets: Secrets,
}

impl Operation for JellyfinTest {
    const NAME: &'static str = "jellyfin_test";
    const DESCRIPTION: &'static str = "Tests each Jellyfin sink in Config, one call to its `url`: `ready`, `down`, `refused`, `wrong_app`, or null.";
    const READ_ONLY: bool = true;
    type Input = NoInput;
    type Output = JellyfinTestOutput;

    async fn call(&self, _: CallContext, _: NoInput) -> Result<JellyfinTestOutput, OperationError> {
        let sinks = Arc::clone(&self.sinks.borrow());
        let tests = sinks.iter().map(|(id, sink)| async move {
            let name = SinkName::of::<JellyfinSink>(id);
            let jellyfin =
                Jellyfin::new(name, sink.clone(), self.http.clone(), self.secrets.clone());
            (id.clone(), jellyfin.reach().await)
        });
        Ok(JellyfinTestOutput {
            sinks: futures::future::join_all(tests).await.into_iter().collect(),
        })
    }
}

/// Each Plex server's answer, by id; null while its token Secret is unset.
#[derive(Debug, Serialize, JsonSchema)]
pub struct PlexTestOutput {
    pub servers: BTreeMap<PlexServerId, Option<Reached>>,
}

struct PlexTest {
    servers: KindReceiver<PlexServer>,
    http: HttpClient,
    secrets: Secrets,
}

impl Operation for PlexTest {
    const NAME: &'static str = "plex_test";
    const DESCRIPTION: &'static str = "Tests each Plex server in Config, one call to its `url`: `ready`, `down`, `refused`, `wrong_app`, or null.";
    const READ_ONLY: bool = true;
    type Input = NoInput;
    type Output = PlexTestOutput;

    async fn call(&self, _: CallContext, _: NoInput) -> Result<PlexTestOutput, OperationError> {
        let servers = Arc::clone(&self.servers.borrow());
        let tests = servers.iter().map(|(id, server)| async move {
            let plex = Plex::new(
                id.clone(),
                server.clone(),
                self.http.clone(),
                self.secrets.clone(),
            );
            (id.clone(), plex.reach().await)
        });
        Ok(PlexTestOutput {
            servers: futures::future::join_all(tests).await.into_iter().collect(),
        })
    }
}
