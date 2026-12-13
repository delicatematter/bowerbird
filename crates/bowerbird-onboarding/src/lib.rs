//! Onboarding, after the first person: the Library's Media paths and the first Library scan. The person
//! is made by `bowerbird-auth`'s anonymous setup route; everything here needs sign-in.

use std::path::{Path, PathBuf};

use bowerbird_config::{Change, Config, ConfigError};
use bowerbird_core::id::{ConfigItemId, MediaPathId};
use bowerbird_core::{
    CallContext, ConfigKind, ErrorKind, Event, EventBus, Library, NoInput, Operation,
    OperationError, Registry, RegistryError, Storage, Tag,
};
use bowerbird_store::{Store, StoreError, Tables, event_log};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

pub const TABLES: Tables = Tables {
    area: "onboarding",
    sql: include_str!("../tables.sql"),
};

pub fn register(
    registry: &mut Registry,
    store: &Store,
    bus: &EventBus,
    config: &Config,
) -> Result<(), RegistryError> {
    let onboarding = Onboarding {
        store: store.clone(),
        bus: bus.clone(),
        config: config.clone(),
    };
    registry
        .register(OnboardingGet(onboarding.clone()))?
        .register(OnboardingSkip(onboarding.clone()))?
        .register(MediaPathAdd(onboarding))?;
    Ok(())
}

#[derive(Clone)]
struct Onboarding {
    store: Store,
    bus: EventBus,
    config: Config,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct OnboardingState {
    /// Media paths the Library has in Config.
    pub media_paths: u32,
    pub skipped: bool,
    /// No Media path and not skipped: the onboarding page asks for media paths next.
    pub unfinished: bool,
}

impl Onboarding {
    async fn state(&self) -> Result<OnboardingState, OperationError> {
        let library = self.library().await?;
        let media_paths = library
            .as_ref()
            .and_then(|item| item.get("media_paths"))
            .and_then(Value::as_object)
            .map_or(0, Map::len);
        let skipped = self
            .store
            .call(|c| {
                let found: Option<i64> = rusqlite::OptionalExtension::optional(c.query_row(
                    "SELECT 1 FROM onboarding_skipped",
                    [],
                    |row| row.get(0),
                ))?;
                Ok(found.is_some())
            })
            .await?;
        let media_paths = u32::try_from(media_paths).unwrap_or(u32::MAX);
        Ok(OnboardingState {
            media_paths,
            skipped,
            unfinished: media_paths == 0 && !skipped,
        })
    }

    /// The Library's Config item as on disk, if there is one.
    async fn library(&self) -> Result<Option<Value>, OperationError> {
        let config = self.config.clone();
        let item = tokio::task::spawn_blocking(move || {
            config.get(<Library as ConfigKind>::KEY, Library::ID)
        })
        .await
        .map_err(|e| OperationError::new(ErrorKind::Internal, e.to_string()))?;
        match item {
            Ok(item) => Ok(item.item),
            Err(ConfigError::NotFound { .. }) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }
}

pub struct OnboardingGet(Onboarding);

impl Operation for OnboardingGet {
    const NAME: &'static str = "onboarding_get";
    const DESCRIPTION: &'static str = "Whether Onboarding is unfinished: the \
        Library has no Media path and nobody skipped it. Then add media paths with media_path_add and time \
        the first Library scan with schedule_set or schedule_run on library_scan.";
    const READ_ONLY: bool = true;
    type Input = NoInput;
    type Output = OnboardingState;

    async fn call(&self, _: CallContext, _: NoInput) -> Result<OnboardingState, OperationError> {
        self.0.state().await
    }
}

pub struct OnboardingSkip(Onboarding);

impl Operation for OnboardingSkip {
    const NAME: &'static str = "onboarding_skip";
    const DESCRIPTION: &'static str = "Skip Onboarding: onboarding_get \
        stops calling it unfinished. Settings still reaches them.";
    type Input = NoInput;
    type Output = OnboardingState;

    async fn call(
        &self,
        context: CallContext,
        _: NoInput,
    ) -> Result<OnboardingState, OperationError> {
        let by = context.caller.to_string();
        let bus = self.0.bus.clone();
        self.0
            .store
            .call(move |c| {
                let transaction = c.transaction()?;
                let added = transaction.execute(
                    "INSERT OR IGNORE INTO onboarding_skipped (id) VALUES (1)",
                    [],
                )?;
                if added == 0 {
                    return Ok(());
                }
                let logged = event_log::append(&transaction, &Event::OnboardingSkipped { by })?;
                transaction.commit()?;
                bus.publish(logged);
                Ok::<_, StoreError>(())
            })
            .await?;
        self.0.state().await
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MediaPathAddInput {
    /// The Media path's name: lowercase letters, digits, `.`, `_` or `-`, e.g. `media`.
    pub media_path_id: MediaPathId,
    /// Absolute; the folder must exist and Bowerbird must be able to read it.
    pub path: PathBuf,
    /// How the folder behaves; left out, a probe decides.
    #[serde(default)]
    pub storage: Option<Storage>,
    /// The Tag of the Titles placed here: `film`, `show`, or a narrower one such as
    /// `standup`. Left out, it holds nothing in particular.
    #[serde(default)]
    pub holds: Option<Tag>,
    /// Make it the default Media path. The first Media path is the default anyway.
    #[serde(default)]
    pub default: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct MediaPathAddOutput {
    pub media_path_id: MediaPathId,
    pub path: PathBuf,
    pub default_media_path: MediaPathId,
}

pub struct MediaPathAdd(Onboarding);

impl Operation for MediaPathAdd {
    const NAME: &'static str = "media_path_add";
    const DESCRIPTION: &'static str = "Add a media path to the Library as a Media path, creating the \
        Library's Config item with it as the default when there is none. Refused unless the \
        folder exists, Bowerbird can read it, it overlaps no other Media path and none of \
        Bowerbird's own folders, and no other Media path holds the same Tag. New Titles carrying \
        that Tag go there. Nothing on disk changes; library_scan reads it. Other changes \
        to Media paths go through config_plan and config_apply on kind library.";
    type Input = MediaPathAddInput;
    type Output = MediaPathAddOutput;

    async fn call(
        &self,
        context: CallContext,
        input: MediaPathAddInput,
    ) -> Result<MediaPathAddOutput, OperationError> {
        let MediaPathAddInput {
            media_path_id,
            path,
            storage,
            holds,
            default,
        } = input;
        let invalid = |message: String| OperationError::new(ErrorKind::InvalidInput, message);
        ConfigItemId::try_new(media_path_id.as_str())
            .map_err(|why| invalid(format!("media_path_id: {why}")))?;
        let checked = path.clone();
        tokio::task::spawn_blocking(move || readable(&checked))
            .await
            .map_err(|e| OperationError::new(ErrorKind::Internal, e.to_string()))?
            .map_err(|why| invalid(format!("path: {why}")))?;
        let mut item = self
            .0
            .library()
            .await?
            .unwrap_or_else(|| json!({"media_paths": {}}));
        let Some(object) = item.as_object_mut() else {
            return Err(invalid("the Library's Config item is not a map".to_owned()));
        };
        let media_paths = object
            .entry("media_paths")
            .or_insert_with(|| json!({}))
            .as_object_mut()
            .ok_or_else(|| invalid("the Library's media paths are not a map".to_owned()))?;
        if media_paths.contains_key(media_path_id.as_str()) {
            return Err(OperationError::new(
                ErrorKind::Conflict,
                format!("media_path_id: a Media path named {media_path_id} exists"),
            ));
        }
        // Validation names whichever of the two comes later by name; here it is the new one.
        if let Some(holds) = &holds {
            let taken = media_paths.iter().find(|(_, media_path)| {
                media_path
                    .get("holds")
                    .and_then(Value::as_str)
                    .and_then(Tag::new)
                    .as_ref()
                    == Some(holds)
            });
            if let Some((other, _)) = taken {
                return Err(invalid(format!("holds: taken by {other}")));
            }
        }
        let mut media_path = json!({ "path": path });
        if let Some(storage) = storage {
            media_path["storage"] = serde_json::to_value(storage)
                .map_err(|e| OperationError::new(ErrorKind::Internal, e.to_string()))?;
        }
        if let Some(holds) = holds {
            media_path["holds"] = json!(holds);
        }
        let first = media_paths.is_empty();
        media_paths.insert(media_path_id.to_string(), media_path);
        if first || default || !object.contains_key("default_media_path") {
            object.insert("default_media_path".to_owned(), json!(media_path_id));
        }
        let default_media_path = MediaPathId::new(
            object
                .get("default_media_path")
                .and_then(Value::as_str)
                .unwrap_or(media_path_id.as_str()),
        );
        let library_id = ConfigItemId::try_new(Library::ID)
            .map_err(|why| OperationError::new(ErrorKind::Internal, why))?;
        let changes = || {
            vec![Change {
                kind: <Library as ConfigKind>::KEY.to_owned(),
                id: library_id.clone(),
                item: Some(item.clone()),
            }]
        };
        let config = self.0.config.clone();
        let planned = changes();
        let plan = tokio::task::spawn_blocking(move || config.plan(planned))
            .await
            .map_err(|e| OperationError::new(ErrorKind::Internal, e.to_string()))??;
        if !plan.errors.is_empty() {
            let why: Vec<String> = plan
                .errors
                .iter()
                .map(|error| {
                    match error
                        .field
                        .strip_prefix(&format!("media_paths.{media_path_id}."))
                    {
                        Some(field) => format!("{field}: {}", error.message),
                        None => format!("{}: {}", error.field, error.message),
                    }
                })
                .collect();
            return Err(invalid(why.join("; ")));
        }
        self.0
            .config
            .apply(changes(), plan.base, &context.caller)
            .await?;
        Ok(MediaPathAddOutput {
            media_path_id,
            path,
            default_media_path,
        })
    }
}

/// Why `path` cannot be a Media path as the disk is now.
fn readable(path: &Path) -> Result<(), String> {
    if !path.is_absolute() {
        return Err("must be absolute".to_owned());
    }
    match std::fs::metadata(path) {
        Ok(found) if found.is_dir() => {}
        Ok(_) => return Err(format!("{} is not a folder", path.display())),
        Err(error) => return Err(format!("no folder at {}: {error}", path.display())),
    }
    std::fs::read_dir(path)
        .map(|_| ())
        .map_err(|error| format!("Bowerbird may not read {}: {error}", path.display()))
}
