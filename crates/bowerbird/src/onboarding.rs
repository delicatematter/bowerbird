//! Onboarding, after the first person: the Library's Media paths, a Tracker, an import, the
//! download client and the first Library scan. The person is made by `bowerbird-auth`'s anonymous
//! setup route; everything here needs sign-in.

use std::sync::Arc;

use bowerbird_core::plugin::MetadataSource;
use bowerbird_core::store::{Store, StoreError, Tables, event_log};
use bowerbird_core::{
    CallContext, ConfigKind, ErrorKind, Event, EventBus, Library, NoInput, Operation,
    OperationError, Registry, RegistryError,
};
use bowerbird_library::onboarding;
use bowerbird_settings::config::{Config, ConfigError, Item};
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::Value;

pub const TABLES: Tables = Tables {
    area: "onboarding",
    sql: include_str!("onboarding/tables.sql"),
    at_open: None,
};

pub fn register(
    registry: &mut Registry,
    store: &Store,
    bus: &EventBus,
    config: &Config,
    metadata_source: &Arc<dyn MetadataSource>,
) -> Result<(), RegistryError> {
    let onboarding = Onboarding {
        store: store.clone(),
        bus: bus.clone(),
        config: config.clone(),
        metadata_source: Arc::clone(metadata_source),
    };
    registry
        .register(OnboardingGet(onboarding.clone()))?
        .register(OnboardingSkip(onboarding))?;
    Ok(())
}

#[derive(Clone)]
struct Onboarding {
    store: Store,
    bus: EventBus,
    config: Config,
    metadata_source: Arc<dyn MetadataSource>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct OnboardingState {
    /// Media paths the Library has in Config.
    pub media_paths: u32,
    /// Tracker items in Config that load, on or off.
    pub trackers: u32,
    pub skipped: bool,
    /// No Media path and not skipped: the onboarding page asks for media paths next.
    pub unfinished: bool,
    /// Why no Title can be looked up yet, such as a missing key; none when one can.
    pub metadata: Option<String>,
}

impl Onboarding {
    async fn state(&self) -> Result<OnboardingState, OperationError> {
        let media_paths = self.media_paths().await?;
        let (skipped, unfinished) = self
            .store
            .call(move |c| {
                Ok((
                    onboarding::skipped(c)?,
                    onboarding::unfinished(c, media_paths)?,
                ))
            })
            .await?;
        Ok(OnboardingState {
            media_paths: u32::try_from(media_paths.unwrap_or(0)).unwrap_or(u32::MAX),
            trackers: self.trackers().await?,
            skipped,
            unfinished,
            metadata: self.metadata_source.unusable().map(|error| error.message),
        })
    }

    /// The Tracker items that load: one Config ignores sets nothing up.
    async fn trackers(&self) -> Result<u32, OperationError> {
        let config = self.config.clone();
        let kinds = tokio::task::spawn_blocking(move || {
            config.list(Some(<bowerbird_indexers::Tracker as ConfigKind>::KEY))
        })
        .await
        .map_err(|e| OperationError::new(ErrorKind::Internal, e.to_string()))??;
        let loaded = kinds
            .iter()
            .flat_map(|kind| &kind.items)
            .filter(|item| item.errors.is_empty())
            .count();
        Ok(u32::try_from(loaded).unwrap_or(u32::MAX))
    }

    /// `None` when `library.yaml` does not load.
    async fn media_paths(&self) -> Result<Option<usize>, OperationError> {
        let Some(library) = self.library().await? else {
            return Ok(Some(0));
        };
        let media_paths = library.item.as_ref().and_then(|i| i.get("media_paths"));
        Ok((library.errors.is_empty())
            .then(|| media_paths.and_then(Value::as_array).map_or(0, Vec::len)))
    }

    /// The Library's Config item as on disk, if there is one.
    async fn library(&self) -> Result<Option<Item>, OperationError> {
        let config = self.config.clone();
        let item = tokio::task::spawn_blocking(move || {
            config.get(<Library as ConfigKind>::KEY, Library::ID)
        })
        .await
        .map_err(|e| OperationError::new(ErrorKind::Internal, e.to_string()))?;
        match item {
            Ok(item) => Ok(Some(item)),
            Err(ConfigError::NotFound { .. }) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }
}

pub struct OnboardingGet(Onboarding);

impl Operation for OnboardingGet {
    const NAME: &'static str = "onboarding_get";
    const DESCRIPTION: &'static str = "Whether Onboarding is unfinished: the \
        Library has no Media path and nobody skipped it. Its steps: Media paths (the library \
        Config item's media_paths, with settings_save); Tracker (a tracker Config item and its \
        access Secrets, with settings_save; `trackers` counts those that load); Import \
        (import_check, import_run); Download client (qbittorrent.url, .username and .password, \
        with settings_save; download_list's `client` tests it); First scan \
        (schedule_set or schedule_run on library_scan); Agent (token_list's mcp_url and \
        Tokens). `metadata` says why no Title can be \
        looked up yet, such as an empty metadata.relay_url or no tmdb.api_key for the source \
        metadata.films or metadata.shows names: save it with settings_save, or another source.";
    const READ_ONLY: bool = true;
    type Input = NoInput;
    type Output = OnboardingState;

    async fn call(&self, _: CallContext, _: NoInput) -> Result<OnboardingState, OperationError> {
        self.0.state().await
    }
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct OnboardingSkipOutput {
    #[serde(flatten)]
    pub state: OnboardingState,
    /// `skipped`; null when it was already: nothing is logged.
    pub change: Option<String>,
}

pub struct OnboardingSkip(Onboarding);

impl Operation for OnboardingSkip {
    const NAME: &'static str = "onboarding_skip";
    const DESCRIPTION: &'static str = "Skip Onboarding: onboarding_get \
        stops calling it unfinished. Settings still reaches them. Refused while the Library \
        has no Media path. Skipped already, `change` is null.";
    type Input = NoInput;
    type Output = OnboardingSkipOutput;

    async fn call(
        &self,
        context: CallContext,
        _: NoInput,
    ) -> Result<OnboardingSkipOutput, OperationError> {
        // onboarding never ends with nowhere to put a Title.
        if self.0.media_paths().await?.unwrap_or(0) == 0 {
            return Err(
                OperationError::new(ErrorKind::Conflict, "the Library has no Media path")
                    .with_hint("add one first"),
            );
        }
        let by = context.caller.to_string();
        let bus = self.0.bus.clone();
        let skipped = self
            .0
            .store
            .call(move |c| {
                let transaction = c.transaction()?;
                let added = transaction.execute(
                    "INSERT OR IGNORE INTO onboarding_skipped (id) VALUES (1)",
                    [],
                )?;
                if added == 0 {
                    return Ok(false);
                }
                let logged = event_log::append(&transaction, &Event::OnboardingSkipped { by })?;
                transaction.commit()?;
                bus.publish(logged);
                Ok::<_, StoreError>(true)
            })
            .await?;
        Ok(OnboardingSkipOutput {
            state: self.0.state().await?,
            change: skipped.then(|| "skipped".to_owned()),
        })
    }
}
