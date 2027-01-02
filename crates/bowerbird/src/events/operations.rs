use std::collections::BTreeMap;
use std::sync::Arc;

use bowerbird_auth::{CallerName, caller_names};
use bowerbird_config::config::KindReceiver;
use bowerbird_core::id::{ConfigItemId, EventId, JellyfinSinkId, PlexServerId, TitleId};
use bowerbird_core::store::{Store, event_log};
use bowerbird_core::{
    CallContext, ErrorKind, Event, Limit, LoggedEvent, NoInput, Offset, Operation, OperationError,
    Page, Reached, Registry, RegistryError, ToolClass, date,
};
use bowerbird_http::HttpClient;
use bowerbird_secrets::Secrets;
use bowerbird_titles::want;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::events::jellyfin_sink::Jellyfin;
use crate::events::jellyfin_sink_config::JellyfinSink;
use crate::events::outlets::Outlets;
use crate::events::plex::Plex;
use crate::events::plex_server_config::PlexServer;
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
    /// Only events with one of these names, e.g. `["title.requested"]`.
    #[serde(default)]
    pub names: Vec<String>,
    /// Only events about this title: its wants, jobs, warnings, tags and changes.
    #[serde(default)]
    pub title_id: Option<TitleId>,
    /// Only events logged before this one. To page back, pass the last event of a page:
    /// unlike `offset`, new events do not shift it.
    #[serde(default)]
    pub before: Option<EventId>,
    /// Only events logged after this one, oldest first.
    #[serde(default)]
    pub after: Option<EventId>,
    /// From the oldest event kept.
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
    /// The name of each user and token an event's `by` holds: a user's display name, else
    /// their email; a token's name, `removed` once it is revoked or expired. A removed user,
    /// and their tokens, keep their names, `removed`.
    pub callers: BTreeMap<String, CallerName>,
    /// RFC 3339, UTC: when the oldest event a list can show was logged. Absent when none.
    #[schemars(with = "Option<bowerbird_core::Timestamp>")]
    pub oldest_at: Option<String>,
}

pub struct EventList {
    store: Store,
}

impl Operation for EventList {
    const NAME: &'static str = "event_list";
    const DESCRIPTION: &'static str = "List events, newest first, or oldest first with \
        `oldest_first` or `after`. To read every event once, across restarts too: start with \
        `oldest_first`, then pass the last event read as `after`; an empty page means nothing \
        new yet. `callers` names each `by`, a removed user or token too. An event id retention \
        pruned is not_found: start again with `oldest_first`.";
    const READ_ONLY: bool = true;
    type Input = EventListInput;
    type Output = EventListOutput;

    async fn call(
        &self,
        _: CallContext,
        input: EventListInput,
    ) -> Result<EventListOutput, OperationError> {
        if let Some(name) = (input.names.iter()).find(|name| !Event::NAMES.contains(&name.as_str()))
        {
            return Err(OperationError::new(
                ErrorKind::InvalidInput,
                format!("no event is named {name}"),
            )
            .with_hint(format!("known: {}", Event::NAMES.join(", "))));
        }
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
            .read(move |connection| {
                let page = event_log::recent(connection, &query)?;
                // A title's events outlive it.
                if let (0, Some(title_id)) = (page.total, &query.title_id) {
                    let of_it = event_log::Recent {
                        title_id: query.title_id.clone(),
                        ..event_log::Recent::default()
                    };
                    if event_log::recent(connection, &of_it)?.total == 0 {
                        want::title(connection, title_id)?;
                    }
                }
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

/// A sink `serve` runs, and how its sending goes.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct SinkStatus {
    /// The sink's config kind, e.g. `jellyfin_sink`.
    pub kind: String,
    pub id: ConfigItemId,
    /// The last event it is done with.
    pub cursor: Option<EventId>,
    /// Why it cannot send; none while it can. It tries again with growing waits.
    #[schemars(with = "Option<bowerbird_core::FreeText>")]
    pub failing: Option<String>,
    /// RFC 3339, UTC.
    #[schemars(with = "Option<bowerbird_core::Timestamp>")]
    pub failed_at: Option<String>,
    /// RFC 3339, UTC: the last send that worked.
    #[schemars(with = "Option<bowerbird_core::Timestamp>")]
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
    const DESCRIPTION: &'static str = "Each sink: where it is in the event log, whether it is \
        failing and why, and its last send.";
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

/// Each Jellyfin sink's answer, by id; null while its key secret is unset.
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
    const DESCRIPTION: &'static str = "Tests each Jellyfin sink in config, one call to its `url`: `ready`, `down`, `refused`, `wrong_app`, or null.";
    const READ_ONLY: bool = true;
    const CLASS: ToolClass = ToolClass::LiveRead;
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

/// Each Plex server's answer, by id; null while its token secret is unset.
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
    const DESCRIPTION: &'static str = "Tests each Plex server in config at its `url`: `ready`, `down`, `refused`, `wrong_app`, `wrong_path` (a path mapping points into none of its libraries), or null.";
    const READ_ONLY: bool = true;
    const CLASS: ToolClass = ToolClass::LiveRead;
    type Input = NoInput;
    type Output = PlexTestOutput;

    async fn call(&self, _: CallContext, _: NoInput) -> Result<PlexTestOutput, OperationError> {
        let servers = Arc::clone(&self.servers.borrow());
        let tests = servers.iter().map(|(id, server)| async move {
            let name = SinkName::of::<PlexServer>(id);
            let plex = Plex::new(
                name,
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
