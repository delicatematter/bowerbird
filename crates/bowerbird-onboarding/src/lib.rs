//! Onboarding, after the first person: the Library's Roots and the first Library scan. The person
//! is made by `bowerbird-auth`'s anonymous setup route; everything here needs sign-in.

use std::path::{Path, PathBuf};

use bowerbird_config::{Change, Config, ConfigError};
use bowerbird_core::id::{ConfigItemId, RootId};
use bowerbird_core::{
    CallContext, ConfigKind, ErrorKind, Event, EventBus, Library, NoInput, Operation,
    OperationError, Registry, RegistryError, Storage, Tag,
};
use bowerbird_store::{Migrations, Store, StoreError, event_log};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

pub const MIGRATIONS: Migrations = Migrations {
    area: "onboarding",
    steps: &[include_str!("../migrations/0001_onboarding.sql")],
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
        .register(RootAdd(onboarding))?;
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
    /// Roots the Library has in Config.
    pub roots: u32,
    pub skipped: bool,
    /// No Root and not skipped: the onboarding page asks for media paths next.
    pub unfinished: bool,
}

impl Onboarding {
    async fn state(&self) -> Result<OnboardingState, OperationError> {
        let library = self.library().await?;
        let roots = library
            .as_ref()
            .and_then(|item| item.get("roots"))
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
        let roots = u32::try_from(roots).unwrap_or(u32::MAX);
        Ok(OnboardingState {
            roots,
            skipped,
            unfinished: roots == 0 && !skipped,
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
        Library has no Root and nobody skipped it. Then add media paths with root_add and time \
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
pub struct RootAddInput {
    /// The Root's name: lowercase letters, digits, `.`, `_` or `-`, e.g. `media`.
    pub root_id: RootId,
    /// Absolute; the folder must exist and Bowerbird must be able to read it.
    pub path: PathBuf,
    /// How the folder behaves; left out, a probe decides.
    #[serde(default)]
    pub storage: Option<Storage>,
    /// The Tag of the Titles placed here: `film`, `show`, or a narrower one such as
    /// `standup`. Left out, it holds nothing in particular.
    #[serde(default)]
    pub holds: Option<Tag>,
    /// Make it the default Root. The first Root is the default anyway.
    #[serde(default)]
    pub default: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct RootAddOutput {
    pub root_id: RootId,
    pub path: PathBuf,
    pub default_root: RootId,
}

pub struct RootAdd(Onboarding);

impl Operation for RootAdd {
    const NAME: &'static str = "root_add";
    const DESCRIPTION: &'static str = "Add a media path to the Library as a Root, creating the \
        Library's Config item with it as the default when there is none. Refused unless the \
        folder exists, Bowerbird can read it, it overlaps no other Root and none of \
        Bowerbird's own folders, and no other Root holds the same Tag. New Titles carrying \
        that Tag go there. Nothing on disk changes; library_scan reads it. Other changes \
        to Roots go through config_plan and config_apply on kind library.";
    type Input = RootAddInput;
    type Output = RootAddOutput;

    async fn call(
        &self,
        context: CallContext,
        input: RootAddInput,
    ) -> Result<RootAddOutput, OperationError> {
        let RootAddInput {
            root_id,
            path,
            storage,
            holds,
            default,
        } = input;
        let invalid = |message: String| OperationError::new(ErrorKind::InvalidInput, message);
        ConfigItemId::try_new(root_id.as_str())
            .map_err(|why| invalid(format!("root_id: {why}")))?;
        let checked = path.clone();
        tokio::task::spawn_blocking(move || readable(&checked))
            .await
            .map_err(|e| OperationError::new(ErrorKind::Internal, e.to_string()))?
            .map_err(|why| invalid(format!("path: {why}")))?;
        let mut item = self
            .0
            .library()
            .await?
            .unwrap_or_else(|| json!({"roots": {}}));
        let Some(object) = item.as_object_mut() else {
            return Err(invalid("the Library's Config item is not a map".to_owned()));
        };
        let roots = object
            .entry("roots")
            .or_insert_with(|| json!({}))
            .as_object_mut()
            .ok_or_else(|| invalid("the Library's roots are not a map".to_owned()))?;
        if roots.contains_key(root_id.as_str()) {
            return Err(OperationError::new(
                ErrorKind::Conflict,
                format!("root_id: a Root named {root_id} exists"),
            ));
        }
        // Validation names whichever of the two comes later by name; here it is the new one.
        if let Some(holds) = &holds {
            let taken = roots.iter().find(|(_, root)| {
                root.get("holds")
                    .and_then(Value::as_str)
                    .and_then(Tag::new)
                    .as_ref()
                    == Some(holds)
            });
            if let Some((other, _)) = taken {
                return Err(invalid(format!("holds: taken by {other}")));
            }
        }
        let mut root = json!({ "path": path });
        if let Some(storage) = storage {
            root["storage"] = serde_json::to_value(storage)
                .map_err(|e| OperationError::new(ErrorKind::Internal, e.to_string()))?;
        }
        if let Some(holds) = holds {
            root["holds"] = json!(holds);
        }
        let first = roots.is_empty();
        roots.insert(root_id.to_string(), root);
        if first || default || !object.contains_key("default_root") {
            object.insert("default_root".to_owned(), json!(root_id));
        }
        let default_root = RootId::new(
            object
                .get("default_root")
                .and_then(Value::as_str)
                .unwrap_or(root_id.as_str()),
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
                .map(
                    |error| match error.field.strip_prefix(&format!("roots.{root_id}.")) {
                        Some(field) => format!("{field}: {}", error.message),
                        None => format!("{}: {}", error.field, error.message),
                    },
                )
                .collect();
            return Err(invalid(why.join("; ")));
        }
        self.0
            .config
            .apply(changes(), plan.base, &context.caller)
            .await?;
        Ok(RootAddOutput {
            root_id,
            path,
            default_root,
        })
    }
}

/// Why `path` cannot be a Root as the disk is now.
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
