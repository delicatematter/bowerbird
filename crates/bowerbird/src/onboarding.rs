//! Onboarding, after the first person: the Library's Media paths, a Tracker, an import, the
//! download client and the first Library scan. The person is made by `bowerbird-auth`'s anonymous
//! setup route; everything here needs sign-in.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use bowerbird_core::id::{ConfigItemId, ProfileId};
use bowerbird_core::plugin::MetadataSource;
use bowerbird_core::store::{Store, StoreError, Tables, event_log};
use bowerbird_core::{
    CallContext, Caller, ConfigKind, ErrorKind, Event, EventBus, Library, NoInput, Operation,
    OperationError, Profile, Registry, RegistryError,
};
use bowerbird_library::{onboarding, warn_not_imported};
use bowerbird_profiles::{Asked, LevelSummary, asked_at_setup};
use bowerbird_settings::config::{Change, Config, ConfigError, Item};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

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
        .register(OnboardingSkip(onboarding.clone()))?
        .register(OnboardingProfiles(onboarding))?;
    Ok(())
}

#[derive(Clone)]
struct Onboarding {
    store: Store,
    bus: EventBus,
    config: Config,
    metadata_source: Arc<dyn MetadataSource>,
}

/// A step of Onboarding, before its last page, which ends it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OnboardingStep {
    Arr,
    Profiles,
    Paths,
    Import,
    Missing,
    Client,
    Tracker,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct OnboardingState {
    /// Media paths the Library has in Config.
    pub media_paths: u32,
    /// Tracker items in Config that load, on or off.
    pub trackers: u32,
    pub skipped: bool,
    /// Not ended with onboarding_skip: the web UI opens nothing else.
    pub unfinished: bool,
    /// Why no Title can be looked up yet, such as a missing key; none when one can.
    pub metadata: Option<String>,
    /// The Profiles onboarding_profiles may still write: each as setup saved it.
    pub profiles: Vec<SetupProfile>,
    /// Whether onboarding_profiles was called.
    pub profiles_answered: bool,
    /// The steps gone on from, done or skipped.
    pub passed: Vec<OnboardingStep>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct SetupProfile {
    pub id: ProfileId,
    /// Whether it takes `lower` too.
    pub allow_lower: bool,
    /// Its own Levels.
    pub levels: Vec<LevelSummary>,
    /// The Levels a yes adds under them.
    pub lower: Vec<LevelSummary>,
}

impl Onboarding {
    async fn state(&self) -> Result<OnboardingState, OperationError> {
        let media_paths = self.media_paths().await?;
        let (skipped, unfinished, profiles_answered, passed) = self
            .store
            .call(move |c| {
                let answered = c.query_row(
                    "SELECT EXISTS (SELECT 1 FROM onboarding_profiles_answered)",
                    [],
                    |row| row.get(0),
                )?;
                Ok((
                    onboarding::skipped(c)?,
                    onboarding::unfinished(c, media_paths)? || onboarding::asking(c)?,
                    answered,
                    passed(c)?,
                ))
            })
            .await?;
        let profiles = (self.as_set_up().await?.into_iter())
            .map(|(asked, allow_lower)| {
                let tolerance = asked.profile.tolerance();
                let shown = |levels: &[bowerbird_core::Level]| {
                    (levels.iter())
                        .map(|level| LevelSummary::of(level, tolerance))
                        .collect()
                };
                SetupProfile {
                    allow_lower,
                    levels: shown(&asked.profile.levels),
                    lower: shown(&asked.lower),
                    id: asked.id,
                }
            })
            .collect();
        Ok(OnboardingState {
            media_paths: u32::try_from(media_paths.unwrap_or(0)).unwrap_or(u32::MAX),
            trackers: self.trackers().await?,
            skipped,
            unfinished,
            metadata: self.metadata_source.unusable().map(|error| error.message),
            profiles,
            profiles_answered,
            passed,
        })
    }

    /// The Profiles still as setup wrote them, with the answer each was written for: one edited,
    /// renamed or removed since is a person's own.
    async fn as_set_up(&self) -> Result<Vec<(Asked, bool)>, OperationError> {
        let config = self.config.clone();
        let read = tokio::task::spawn_blocking(move || {
            let mut found = Vec::new();
            for asked in asked_at_setup() {
                let item = match config.get(<Profile as ConfigKind>::KEY, asked.id.as_str()) {
                    Ok(item) => item.item,
                    Err(ConfigError::NotFound { .. }) => continue,
                    Err(error) => return Err(error),
                };
                let saved: Option<Profile> = item.and_then(|i| serde_json::from_value(i).ok());
                let answer = [false, true]
                    .into_iter()
                    .find(|answer| saved.as_ref() == Some(&asked.answered(*answer)));
                found.extend(answer.map(|answer| (asked, answer)));
            }
            Ok(found)
        })
        .await
        .map_err(|e| OperationError::new(ErrorKind::Internal, e.to_string()))?;
        Ok(read?)
    }

    /// Writes each Profile whose answer changed. Its ids name Profiles as setup wrote them.
    async fn answer_profiles(
        &self,
        allow_lower: &[ProfileId],
        by: &Caller,
    ) -> Result<Vec<ProfileId>, OperationError> {
        let found = self.as_set_up().await?;
        let own = |id: &&ProfileId| !found.iter().any(|(asked, _)| asked.id == **id);
        if let Some(id) = allow_lower.iter().find(own) {
            return Err(OperationError::new(
                ErrorKind::InvalidInput,
                format!("allow_lower: {id} is not a Profile as setup saved it"),
            )
            .with_hint("onboarding_get lists them; edit any other with settings_save"));
        }
        let mut changes = Vec::new();
        let mut changed = Vec::new();
        for (asked, was) in found {
            let now = allow_lower.contains(&asked.id);
            if now == was {
                continue;
            }
            let item_id = ConfigItemId::try_new(asked.id.as_str())
                .map_err(|e| OperationError::new(ErrorKind::Internal, e.to_string()))?;
            changes.push(Change {
                kind: <Profile as ConfigKind>::KEY.to_owned(),
                id: item_id,
                item: Some(json!(asked.answered(now))),
                // One edited meanwhile is refused, not overwritten.
                was: Some(json!(asked.answered(was))),
                renamed_from: None,
            });
            changed.push(asked.id);
        }
        if !changes.is_empty() {
            (self
                .config
                .save(changes, None, BTreeMap::new(), BTreeSet::new(), by))
            .await?;
        }
        Ok(changed)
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

/// A step only an older or a newer build has is left out.
fn passed(connection: &Connection) -> Result<Vec<OnboardingStep>, StoreError> {
    let mut read = connection.prepare("SELECT step FROM onboarding_step_passed")?;
    let steps = read
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok((steps.into_iter())
        .filter_map(|step| serde_json::from_value(Value::String(step)).ok())
        .collect())
}

pub struct OnboardingGet(Onboarding);

impl Operation for OnboardingGet {
    const NAME: &'static str = "onboarding_get";
    const DESCRIPTION: &'static str = "Whether Onboarding is unfinished: nobody ended it with \
        onboarding_skip. Its steps: Radarr and Sonarr (import_check); Profiles \
        (new_want_profile_set, onboarding_profiles); Media paths (the library Config item's \
        media_paths, with settings_save, which scans each, then import_run, and import_rescan \
        while import_get lists `unseen` folders); Import \
        (library_unmatched, then library_adopt or library_ignore for each); Missing \
        (import_get's `compared`); Download client (qbittorrent.url, .username and .password, \
        with settings_save; download_list's `client` tests it); \
        Tracker (a tracker Config item and its access Secrets, with settings_save), which \
        starts a search for everything missing. `metadata` says why no Title can be looked up yet, such as an empty \
        metadata.relay_url or no tmdb.api_key: save it with settings_save.";
    const READ_ONLY: bool = true;
    type Input = NoInput;
    type Output = OnboardingState;

    async fn call(&self, _: CallContext, _: NoInput) -> Result<OnboardingState, OperationError> {
        self.0.state().await
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OnboardingSkipInput {
    /// Only record that this step was gone on from; Onboarding goes on.
    #[serde(default)]
    pub step: Option<OnboardingStep>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct OnboardingSkipOutput {
    #[serde(flatten)]
    pub state: OnboardingState,
    /// `skipped`, or `passed` for a step; null when it was already.
    pub change: Option<String>,
}

pub struct OnboardingSkip(Onboarding);

impl Operation for OnboardingSkip {
    const NAME: &'static str = "onboarding_skip";
    const DESCRIPTION: &'static str = "End Onboarding, every step done or not: \
        onboarding_get stops calling it unfinished. Refused while the Library has no Media path. Ended already, `change` is \
        null. With `step`, only that step is passed.";
    type Input = OnboardingSkipInput;
    type Output = OnboardingSkipOutput;

    async fn call(
        &self,
        context: CallContext,
        input: OnboardingSkipInput,
    ) -> Result<OnboardingSkipOutput, OperationError> {
        if let Some(step) = input.step {
            let added = (self.0.store)
                .call(move |c| {
                    Ok(c.execute(
                        "INSERT OR IGNORE INTO onboarding_step_passed (step) VALUES (?1)",
                        [json!(step).as_str()],
                    )?)
                })
                .await?;
            return Ok(OnboardingSkipOutput {
                state: self.0.state().await?,
                change: (added > 0).then(|| "passed".to_owned()),
            });
        }
        // Onboarding never ends with nowhere to put a Title.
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
                // What waits for import is a Warning from here on.
                let mut logged = vec![logged];
                logged.extend(warn_not_imported(&transaction)?);
                transaction.commit()?;
                for event in logged {
                    bus.publish(event);
                }
                Ok::<_, StoreError>(true)
            })
            .await?;
        Ok(OnboardingSkipOutput {
            state: self.0.state().await?,
            change: skipped.then(|| "skipped".to_owned()),
        })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OnboardingProfilesInput {
    /// The ones that take the resolution below too, until their own is out. All others take
    /// their own only.
    #[serde(default)]
    pub allow_lower: Vec<ProfileId>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct OnboardingProfilesOutput {
    #[serde(flatten)]
    pub state: OnboardingState,
    /// The Profiles written; null when each was so already.
    pub change: Option<Vec<ProfileId>>,
}

pub struct OnboardingProfiles(Onboarding);

impl Operation for OnboardingProfiles {
    const NAME: &'static str = "onboarding_profiles";
    const DESCRIPTION: &'static str = "Answer Onboarding's Profiles step: which of \
        onboarding_get's `profiles` also take their `lower` Levels and upgrade once their own \
        is out. One edited since setup is left as it is.";
    type Input = OnboardingProfilesInput;
    type Output = OnboardingProfilesOutput;

    async fn call(
        &self,
        context: CallContext,
        input: OnboardingProfilesInput,
    ) -> Result<OnboardingProfilesOutput, OperationError> {
        let changed = (self.0)
            .answer_profiles(&input.allow_lower, &context.caller)
            .await?;
        (self.0.store)
            .call(|c| {
                c.execute(
                    "INSERT OR IGNORE INTO onboarding_profiles_answered (id) VALUES (1)",
                    [],
                )?;
                Ok(())
            })
            .await?;
        Ok(OnboardingProfilesOutput {
            state: self.0.state().await?,
            change: (!changed.is_empty()).then_some(changed),
        })
    }
}
