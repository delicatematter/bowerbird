use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bowerbird_core::EventBus;
use bowerbird_core::confined;
use bowerbird_core::id::{ConfigItemId, EventId};
use bowerbird_core::{
    Caller, ConfigAction, ConfigChange, ConfigKind, ErrorKind, Event, OperationError,
    ValidationError,
};
use bowerbird_secrets::{Plaintext, SecretName, Secrets};
use bowerbird_settings::{Field, Prepared, SaveError, SavedSettings, fields_of, item_errors};
use bowerbird_store::{Store, StoreError, event_log};
use rusqlite::Connection;
use schemars::JsonSchema;
use schemars::generate::SchemaSettings;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest as _, Sha256};
use tokio::sync::watch;

use crate::diff::{FieldDiff, diff};
use crate::secret_fields::secret_fields;
use crate::text_diff::text_diff;
use crate::unknown_fields::{UnknownKey, strip_unknown};

const EXTENSION: &str = "yaml";

pub use bowerbird_core::KindReceiver;

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("config kind {0} claimed twice")]
    Duplicate(&'static str),
    #[error("unknown config kind {kind}; known: {known}")]
    UnknownKind { kind: String, known: String },
    #[error("no {kind} named {id}")]
    NotFound { kind: String, id: String },
    #[error("{}", describe(.0))]
    Invalid(Vec<ItemError>),
    #[error("the Config changed since this plan was made")]
    Conflict,
    #[error("{}: {source}", path.display())]
    Io { path: PathBuf, source: io::Error },
    #[error("cannot write config item as YAML: {0}")]
    Serialize(String),
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Settings(#[from] SaveError),
}

fn describe(errors: &[ItemError]) -> String {
    let lines: Vec<String> = errors.iter().map(ToString::to_string).collect();
    lines.join("; ")
}

impl From<ConfigError> for OperationError {
    fn from(error: ConfigError) -> Self {
        match error {
            ConfigError::NotFound { .. } => Self::new(ErrorKind::NotFound, error.to_string()),
            ConfigError::UnknownKind { .. } => {
                Self::new(ErrorKind::InvalidInput, error.to_string())
                    .with_hint("config_list lists every kind")
            }
            ConfigError::Invalid(_) => Self::new(ErrorKind::InvalidInput, error.to_string())
                .with_hint(
                    "config_plan shows every error without writing; config_schema has the schema",
                ),
            ConfigError::Conflict => Self::new(ErrorKind::Conflict, error.to_string())
                .with_hint("run config_plan again, review it, and apply with its new base"),
            ConfigError::Io { .. } => Self::new(ErrorKind::Unavailable, error.to_string())
                .with_hint("check that the state folder exists and is writable"),
            ConfigError::Store(error) => error.into(),
            ConfigError::Settings(error) => error.into(),
            ConfigError::Duplicate(_) | ConfigError::Serialize(_) => {
                Self::new(ErrorKind::Internal, error.to_string())
            }
        }
    }
}

/// A validation error with the item it belongs to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct ItemError {
    pub kind: String,
    pub id: ConfigItemId,
    /// Dotted path inside the item; empty for the item as a whole.
    pub field: String,
    pub message: String,
}

impl std::fmt::Display for ItemError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.field.is_empty() {
            write!(f, "{} {}: {}", self.kind, self.id, self.message)
        } else {
            write!(
                f,
                "{} {} {}: {}",
                self.kind, self.id, self.field, self.message
            )
        }
    }
}

/// One item to create, replace or delete.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Change {
    pub kind: String,
    pub id: ConfigItemId,
    /// The whole item, as config_schema describes it. Null deletes the item.
    pub item: Option<Value>,
}

/// What an apply would do. Changes that leave an item as it is are left out.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Plan {
    /// The files this plan read, hashed. config_apply takes it back and refuses the
    /// change if any of them changed since.
    pub base: String,
    pub changes: Vec<PlannedChange>,
    /// Apply refuses the plan while any are left.
    pub errors: Vec<ItemError>,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct PlannedChange {
    pub kind: String,
    pub id: ConfigItemId,
    pub action: ConfigAction,
    pub fields: Vec<FieldDiff>,
    /// The file as a line diff: `-` removed, `+` added, a space for context, `@@` for
    /// unchanged lines left out.
    pub diff: String,
    /// The file's comments below its top are lost: a rewrite keeps only the comment block
    /// the file starts with.
    pub comments_lost: bool,
    #[serde(skip)]
    item: Option<Value>,
    /// The new file; absent for a delete.
    #[serde(skip)]
    text: Option<String>,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Applied {
    /// The `config_applied` Event in the event log; absent when nothing changed.
    pub event_id: Option<EventId>,
    pub changes: Vec<PlannedChange>,
}

/// What [`Config::save`] wrote.
#[derive(Debug)]
pub struct Saved {
    /// `None` when it had no Config changes.
    pub applied: Option<Applied>,
    /// The settings keys saved.
    pub settings: Vec<String>,
}

/// One file as it is on disk.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Item {
    pub id: ConfigItemId,
    /// Absent when the file is not valid YAML.
    pub item: Option<Value>,
    /// The file as written.
    pub text: String,
    /// Non-empty when the running process ignores this file.
    pub errors: Vec<ValidationError>,
    /// Keys no field of the kind names, by dotted path; left out when loading.
    pub unknown: Vec<String>,
}

/// A Config kind and every item in its folder.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct KindItems {
    pub kind: String,
    /// Under the config directory: `indexers`.
    pub folder: String,
    pub items: Vec<Item>,
}

/// The config directory and the kinds claimed from it. Cheap to clone; claim every kind
/// before [`crate::register`], which takes a copy.
#[derive(Clone)]
pub struct Config {
    dir: PathBuf,
    store: Store,
    bus: EventBus,
    secrets: Secrets,
    kinds: BTreeMap<&'static str, Arc<dyn AnyKind>>,
}

/// Where a Config item names a Secret.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct ItemSecret {
    pub kind: &'static str,
    pub id: ConfigItemId,
    pub field: String,
    pub name: SecretName,
}

impl Config {
    /// `dir` is `config/` in the state folder.
    pub fn new(dir: PathBuf, store: Store, bus: EventBus, secrets: Secrets) -> Self {
        Self {
            dir,
            store,
            bus,
            secrets,
            kinds: BTreeMap::new(),
        }
    }

    pub fn secrets(&self) -> &Secrets {
        &self.secrets
    }

    /// Sets a Secret and logs `secret_set`, naming `by` and never the value.
    pub async fn set_secret(
        &self,
        name: SecretName,
        value: Plaintext,
        by: &Caller,
    ) -> Result<(), OperationError> {
        self.secrets.set(name.clone(), value).await?;
        self.log(Event::SecretSaved {
            by: by.to_string(),
            secret: name.to_string(),
        })
        .await
    }

    /// Deletes a Secret and logs `secret_removed`, naming `by`.
    pub async fn remove_secret(&self, name: SecretName, by: &Caller) -> Result<(), OperationError> {
        self.secrets.delete(name.clone()).await?;
        self.log(Event::SecretRemoved {
            by: by.to_string(),
            secret: name.to_string(),
        })
        .await
    }

    async fn log(&self, event: Event) -> Result<(), OperationError> {
        let logged = self
            .store
            .call(move |connection| event_log::append(connection, &event))
            .await?;
        self.bus.publish(logged);
        Ok(())
    }

    /// Hands every kind's items to its receivers again, so a Secret set or deleted is in
    /// force at once. Blocks on file I/O.
    pub fn refresh(&self) -> Result<(), ConfigError> {
        for any in self.kinds.values() {
            any.publish(&read_folder(&self.dir.join(any.folder()))?);
        }
        Ok(())
    }

    /// Every Secret named in any item on disk, valid or not. Blocks on file I/O.
    pub fn item_secrets(&self) -> Result<Vec<ItemSecret>, ConfigError> {
        let mut found = Vec::new();
        for (kind, any) in &self.kinds {
            for (id, file) in read_folder(&self.dir.join(any.folder()))? {
                let Ok(content) = file.content else {
                    continue;
                };
                for (field, name) in any.secret_fields(&content) {
                    found.push(ItemSecret {
                        kind,
                        id: id.clone(),
                        field,
                        name,
                    });
                }
            }
        }
        Ok(found)
    }

    /// Claims kind `K` and loads its items. Files that fail validation are logged and
    /// left out, so a bad file never stops the process an agent would fix it through.
    /// Blocks on file I/O.
    pub fn kind<K: ConfigKind>(&mut self) -> Result<KindReceiver<K>, ConfigError> {
        self.kind_validated(|_: &K| Vec::new())
    }

    /// [`Self::kind`], with `validate` run after `K::validate` on every item: for checks
    /// that need what core cannot see, such as a Profile's Rules.
    pub fn kind_validated<K: ConfigKind>(
        &mut self,
        validate: impl Fn(&K) -> Vec<ValidationError> + Send + Sync + 'static,
    ) -> Result<KindReceiver<K>, ConfigError> {
        if self.kinds.contains_key(K::KEY) {
            return Err(ConfigError::Duplicate(K::KEY));
        }
        let (sender, receiver) = watch::channel(Arc::new(BTreeMap::new()));
        let schema = schema_for::<K>();
        let kind: Arc<dyn AnyKind> = Arc::new(TypedKind::<K> {
            sender,
            validate: Box::new(validate),
            fields: fields_of_kind(&schema),
            schema,
            secrets: self.secrets.clone(),
        });
        kind.publish(&read_folder(&self.dir.join(K::FOLDER))?);
        self.kinds.insert(K::KEY, kind);
        Ok(receiver)
    }

    pub fn schemas(&self) -> BTreeMap<&'static str, Value> {
        self.kinds
            .iter()
            .map(|(key, kind)| (*key, kind.schema()))
            .collect()
    }

    pub fn schema(&self, kind: &str) -> Result<Value, ConfigError> {
        Ok(self.lookup(kind)?.schema())
    }

    /// Every item of `kind`, or of every kind. Blocks on file I/O.
    pub fn list(&self, kind: Option<&str>) -> Result<Vec<KindItems>, ConfigError> {
        let keys: Vec<&str> = match kind {
            Some(kind) => vec![self.lookup(kind).map(|_| kind)?],
            None => self.kinds.keys().copied().collect(),
        };
        let mut kinds = Vec::new();
        for key in keys {
            let any = self.lookup(key)?;
            let files = read_folder(&self.dir.join(any.folder()))?;
            kinds.push(KindItems {
                kind: key.to_owned(),
                folder: any.folder().to_owned(),
                items: files
                    .into_iter()
                    .map(|(id, file)| item(any.as_ref(), id, file))
                    .collect(),
            });
        }
        Ok(kinds)
    }

    /// Blocks on file I/O.
    pub fn get(&self, kind: &str, id: &str) -> Result<Item, ConfigError> {
        let any = self.lookup(kind)?;
        let not_found = || ConfigError::NotFound {
            kind: kind.to_owned(),
            id: id.to_owned(),
        };
        let id = ConfigItemId::try_new(id).map_err(|_| not_found())?;
        let file = read_file(&self.path(any.as_ref(), &id))?.ok_or_else(not_found)?;
        Ok(item(any.as_ref(), id, file))
    }

    /// Diffs `changes` against the files and validates them; writes nothing. Blocks on
    /// file I/O.
    pub fn plan(&self, changes: Vec<Change>) -> Result<Plan, ConfigError> {
        let mut plan = Plan {
            base: String::new(),
            changes: Vec::new(),
            errors: Vec::new(),
        };
        let mut base = Sha256::new();
        let mut seen = BTreeSet::new();
        for change in changes {
            let error = |field: &str, message: String| ItemError {
                kind: change.kind.clone(),
                id: change.id.clone(),
                field: field.to_owned(),
                message,
            };
            let Some(any) = self.kinds.get(change.kind.as_str()) else {
                plan.errors
                    .push(error("", self.unknown(&change.kind).to_string()));
                continue;
            };
            if !seen.insert((change.kind.clone(), change.id.clone())) {
                plan.errors
                    .push(error("", "changed twice in one plan".to_owned()));
                continue;
            }
            let before = read_file(&self.path(any.as_ref(), &change.id))?;
            base.update(format!("{}/{}\0", change.kind, change.id));
            if let Some(before) = &before {
                base.update(before.text.as_bytes());
            }
            base.update([0xff]);
            if let Some(item) = &change.item {
                for invalid in any.check(&change.id, item) {
                    plan.errors.push(error(&invalid.field, invalid.message));
                }
                // One the file already has is kept, wherever its list item moved; a new one
                // is a typo.
                let kept: BTreeSet<String> = match &before {
                    Some(File {
                        content: Ok(content),
                        ..
                    }) => any
                        .unknown(content)
                        .into_iter()
                        .map(|unknown| unknown.unindexed)
                        .collect(),
                    _ => BTreeSet::new(),
                };
                for unknown in any.unknown(item) {
                    if !kept.contains(&unknown.unindexed) {
                        plan.errors.push(error(
                            &unknown.key,
                            "no such field; config_schema has the kind's fields".to_owned(),
                        ));
                    }
                }
            }
            let (before_text, before_item) = match before {
                Some(File {
                    text,
                    content: Ok(content),
                }) => (Some(text), Some(content)),
                // An unparseable file is still there to replace or delete.
                Some(File {
                    text,
                    content: Err(_),
                }) => (Some(text), Some(Value::Null)),
                None => (None, None),
            };
            let action = match (&before_item, &change.item) {
                (None, None) => {
                    plan.errors
                        .push(error("", "no such item to delete".to_owned()));
                    continue;
                }
                (None, Some(_)) => ConfigAction::Create,
                (Some(_), Some(_)) => ConfigAction::Update,
                (Some(_), None) => ConfigAction::Delete,
            };
            let fields = diff(before_item.as_ref(), change.item.as_ref());
            if fields.is_empty() {
                continue;
            }
            let before_text = before_text.unwrap_or_default();
            let text = change
                .item
                .as_ref()
                .map(|item| render(item, &before_text))
                .transpose()?;
            let comments_lost =
                action == ConfigAction::Update && has_comments(after_header(&before_text));
            plan.changes.push(PlannedChange {
                kind: change.kind,
                id: change.id,
                action,
                fields,
                diff: text_diff(&before_text, text.as_deref().unwrap_or_default()),
                comments_lost,
                item: change.item,
                text,
            });
        }
        plan.base = base.finalize().iter().fold(String::new(), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        });
        Ok(plan)
    }

    /// Plans, then writes each file atomically and records a `config_applied` Event in the
    /// same transaction, then hands every changed kind's items to its receivers. Refuses
    /// the whole change if the plan has any error or its files are no longer at `base`.
    pub async fn apply(
        &self,
        changes: Vec<Change>,
        base: String,
        by: &Caller,
    ) -> Result<Applied, ConfigError> {
        let config = self.clone();
        let by = by.to_string();
        // Inside the store's call so applies run one at a time and the plan cannot go
        // stale between its check and the write.
        self.store
            .call(move |connection| Ok(config.apply_blocking(connection, changes, &base, by)))
            .await?
    }

    /// Applies `changes` and then writes the settings `prepared` checked, inside the
    /// store's call as [`Self::apply`] is. Check both first: an error in either would
    /// otherwise leave the other written.
    pub async fn save(
        &self,
        changes: Vec<Change>,
        settings: Arc<SavedSettings>,
        prepared: Option<Prepared>,
        by: &Caller,
    ) -> Result<Saved, ConfigError> {
        let config = self.clone();
        let by = by.to_string();
        self.store
            .call(move |connection| {
                Ok(config.save_blocking(connection, changes, &settings, prepared, by))
            })
            .await?
    }

    fn save_blocking(
        &self,
        connection: &mut Connection,
        changes: Vec<Change>,
        settings: &SavedSettings,
        prepared: Option<Prepared>,
        by: String,
    ) -> Result<Saved, ConfigError> {
        // Saves run one at a time inside the store's call, so what passes here still
        // holds at the commit below: Config is never applied for settings that then fail.
        if let Some(prepared) = &prepared {
            settings.can_commit(prepared)?;
        }
        let applied = if changes.is_empty() {
            None
        } else {
            let base = self.plan(changes.clone())?.base;
            Some(self.apply_blocking(connection, changes, &base, by.clone())?)
        };
        let Some(prepared) = prepared else {
            return Ok(Saved {
                applied,
                settings: Vec::new(),
            });
        };
        let keys = settings.commit(prepared)?;
        let transaction = connection.transaction().map_err(StoreError::from)?;
        let event = Event::SettingsSaved {
            by,
            keys: keys.clone(),
        };
        let logged = event_log::append(&transaction, &event)?;
        transaction.commit().map_err(StoreError::from)?;
        self.bus.publish(logged);
        Ok(Saved {
            applied,
            settings: keys,
        })
    }

    fn apply_blocking(
        &self,
        connection: &mut Connection,
        changes: Vec<Change>,
        base: &str,
        by: String,
    ) -> Result<Applied, ConfigError> {
        let plan = self.plan(changes)?;
        if plan.base != base {
            return Err(ConfigError::Conflict);
        }
        if !plan.errors.is_empty() {
            return Err(ConfigError::Invalid(plan.errors));
        }
        if plan.changes.is_empty() {
            return Ok(Applied {
                event_id: None,
                changes: plan.changes,
            });
        }
        let transaction = connection.transaction().map_err(StoreError::from)?;
        let event = Event::ConfigApplied {
            by,
            changes: plan
                .changes
                .iter()
                .map(|change| ConfigChange {
                    kind: change.kind.clone(),
                    id: change.id.clone(),
                    action: change.action,
                    item: change.item.clone(),
                })
                .collect(),
        };
        let logged = event_log::append(&transaction, &event)?;
        let event_id = logged.id.clone();
        let mut touched = BTreeSet::new();
        let written = self
            .write(&plan.changes, &mut touched)
            .and_then(|()| Ok(transaction.commit().map_err(StoreError::from)?));
        // Even after a failure partway: receivers must match the files already written.
        let published = touched.into_iter().try_for_each(|kind| {
            let any = self.lookup(kind)?;
            any.publish(&read_folder(&self.dir.join(any.folder()))?);
            Ok::<_, ConfigError>(())
        });
        written?;
        self.bus.publish(logged);
        published?;
        Ok(Applied {
            event_id: Some(event_id),
            changes: plan.changes,
        })
    }

    fn write<'a>(
        &self,
        changes: &'a [PlannedChange],
        touched: &mut BTreeSet<&'a str>,
    ) -> Result<(), ConfigError> {
        for change in changes {
            let any = self.lookup(&change.kind)?;
            let path = self.path(any.as_ref(), &change.id);
            touched.insert(change.kind.as_str());
            match &change.text {
                Some(text) => write_atomically(&path, text)?,
                None => {
                    confined::remove_file(&self.dir, &path).map_err(|source| ConfigError::Io {
                        path: path.clone(),
                        source,
                    })?
                }
            }
        }
        Ok(())
    }

    fn lookup(&self, kind: &str) -> Result<&Arc<dyn AnyKind>, ConfigError> {
        self.kinds.get(kind).ok_or_else(|| self.unknown(kind))
    }

    fn unknown(&self, kind: &str) -> ConfigError {
        let known: Vec<&str> = self.kinds.keys().copied().collect();
        ConfigError::UnknownKind {
            kind: kind.to_owned(),
            known: known.join(", "),
        }
    }

    fn path(&self, any: &dyn AnyKind, id: &ConfigItemId) -> PathBuf {
        self.dir
            .join(any.folder())
            .join(format!("{id}.{EXTENSION}"))
    }
}

/// A kind with its Rust type erased, so the operations can take its key as a string.
trait AnyKind: Send + Sync {
    fn folder(&self) -> &'static str;
    fn schema(&self) -> Value;
    fn check(&self, id: &ConfigItemId, item: &Value) -> Vec<ValidationError>;
    /// [`Self::check`], and each Secret the item names that is not set: what keeps a
    /// file out of the receivers.
    fn check_loaded(&self, id: &ConfigItemId, item: &Value) -> Vec<ValidationError>;
    fn secret_fields(&self, item: &Value) -> BTreeSet<(String, SecretName)>;
    /// The keys of `item` no field names, which parsing leaves out.
    fn unknown(&self, item: &Value) -> Vec<UnknownKey>;
    fn publish(&self, files: &[(ConfigItemId, File)]);
}

type Validate<K> = Box<dyn Fn(&K) -> Vec<ValidationError> + Send + Sync>;

struct TypedKind<K: ConfigKind> {
    sender: watch::Sender<Arc<BTreeMap<K::Id, K>>>,
    validate: Validate<K>,
    schema: Value,
    fields: Vec<Field>,
    secrets: Secrets,
}

/// A kind's Fields, as config_schema serves them.
pub(crate) fn fields_of_kind(schema: &Value) -> Vec<Field> {
    let empty = Map::new();
    let definitions = schema
        .get("$defs")
        .and_then(Value::as_object)
        .unwrap_or(&empty);
    fields_of(schema, definitions, "", None)
}

fn schema_for<K: JsonSchema>() -> Value {
    SchemaSettings::draft2020_12()
        .into_generator()
        .into_root_schema_for::<K>()
        .to_value()
}

impl<K: ConfigKind> TypedKind<K> {
    fn parse(&self, id: &ConfigItemId, item: &Value) -> Result<K, Vec<ValidationError>> {
        if let Some(message) = K::refuse_id(id) {
            return Err(vec![ValidationError::new("", message)]);
        }
        let refused = item_errors(&self.fields, item);
        if !refused.is_empty() {
            return Err(refused);
        }
        let mut known = item.clone();
        strip_unknown(&mut known, &self.schema);
        let parsed: K = serde_path_to_error::deserialize(known).map_err(|error| {
            let field = match error.path().to_string() {
                root if root == "." => String::new(),
                field => field,
            };
            vec![ValidationError::new(field, error.into_inner().to_string())]
        })?;
        let mut errors = parsed.validate();
        // The extra check may assume the shape K::validate guarantees.
        if errors.is_empty() {
            errors = (self.validate)(&parsed);
        }
        if errors.is_empty() {
            Ok(parsed)
        } else {
            Err(errors)
        }
    }
}

impl<K: ConfigKind> AnyKind for TypedKind<K> {
    fn folder(&self) -> &'static str {
        K::FOLDER
    }

    fn schema(&self) -> Value {
        self.schema.clone()
    }

    fn check(&self, id: &ConfigItemId, item: &Value) -> Vec<ValidationError> {
        self.parse(id, item).err().unwrap_or_default()
    }

    fn check_loaded(&self, id: &ConfigItemId, item: &Value) -> Vec<ValidationError> {
        let mut errors = self.check(id, item);
        for (field, name) in self.secret_fields(item) {
            if !self.secrets.is_set(&name) {
                errors.push(ValidationError::new(
                    field,
                    format!("Secret {name} is not set"),
                ));
            }
        }
        errors
    }

    fn secret_fields(&self, item: &Value) -> BTreeSet<(String, SecretName)> {
        secret_fields(item, &self.schema)
    }

    fn unknown(&self, item: &Value) -> Vec<UnknownKey> {
        strip_unknown(&mut item.clone(), &self.schema)
    }

    fn publish(&self, files: &[(ConfigItemId, File)]) {
        let mut items = BTreeMap::new();
        for (id, file) in files {
            let parsed = match &file.content {
                Ok(content) => match self.check_loaded(id, content) {
                    errors if errors.is_empty() => self.parse(id, content),
                    errors => Err(errors),
                },
                Err(error) => Err(vec![error.clone()]),
            };
            match parsed {
                Ok(item) => {
                    if let Ok(content) = &file.content {
                        for unknown in self.unknown(content) {
                            tracing::warn!(
                                kind = K::KEY,
                                id = id.as_str(),
                                field = unknown.key,
                                "no such field; left out"
                            );
                        }
                    }
                    items.insert(K::Id::from(id.clone()), item);
                }
                Err(errors) => {
                    for error in errors {
                        tracing::warn!(
                            kind = K::KEY,
                            id = id.as_str(),
                            field = error.field,
                            "ignoring invalid config item: {}",
                            error.message
                        );
                    }
                }
            }
        }
        self.sender.send_replace(Arc::new(items));
    }
}

fn item(any: &dyn AnyKind, id: ConfigItemId, file: File) -> Item {
    match file.content {
        Ok(content) => Item {
            errors: any.check_loaded(&id, &content),
            unknown: any
                .unknown(&content)
                .into_iter()
                .map(|unknown| unknown.key)
                .collect(),
            id,
            item: Some(content),
            text: file.text,
        },
        Err(error) => Item {
            id,
            item: None,
            text: file.text,
            errors: vec![error],
            unknown: Vec::new(),
        },
    }
}

/// The new file: the old file's leading comment block, then the item. Keys come out in
/// one order every time, so a rewrite changes only the lines that changed.
fn render(item: &Value, before: &str) -> Result<String, ConfigError> {
    let body =
        serde_saphyr::to_string(item).map_err(|error| ConfigError::Serialize(error.to_string()))?;
    let header = &before[..before.len() - after_header(before).len()];
    Ok(format!("{header}{body}"))
}

/// `text` from the first line that is neither blank nor a comment.
fn after_header(text: &str) -> &str {
    let mut rest = text;
    while let Some((line, next)) = rest.split_once('\n') {
        let line = line.trim_start();
        if !(line.is_empty() || line.starts_with('#')) {
            break;
        }
        rest = next;
    }
    // A last comment line with no newline after it is header too.
    if rest.trim_start().is_empty() || rest.trim_start().starts_with('#') {
        return &rest[rest.len()..];
    }
    rest
}

/// A `#` that starts a line or follows a space. It can also be inside a quoted or block
/// string; the cost of that is a needless warning.
fn has_comments(text: &str) -> bool {
    text.lines()
        .any(|line| line.trim_start().starts_with('#') || line.contains(" #"))
}

/// Every `<id>.yaml` in `folder`, by id. A missing folder has no items. Dotfiles are
/// skipped: they are apply's temporary files.
fn read_folder(folder: &Path) -> Result<Vec<(ConfigItemId, File)>, ConfigError> {
    let io_error = |source| ConfigError::Io {
        path: folder.to_owned(),
        source,
    };
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(io_error(error)),
    };
    let mut files = Vec::new();
    for entry in entries {
        let path = entry.map_err(io_error)?.path();
        if path.extension().and_then(|e| e.to_str()) != Some(EXTENSION) {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        if stem.starts_with('.') {
            continue;
        }
        // No operation can name such a file, so it is not an item; the operator renames it.
        let id = match ConfigItemId::try_new(stem) {
            Ok(id) => id,
            Err(message) => {
                tracing::warn!(path = %path.display(), "ignoring config file: {message}");
                continue;
            }
        };
        if let Some(file) = read_file(&path)? {
            files.push((id, file));
        }
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(files)
}

struct File {
    text: String,
    /// The YAML as JSON, or why it does not parse.
    content: Result<Value, ValidationError>,
}

/// `None` when the file does not exist.
fn read_file(path: &Path) -> Result<Option<File>, ConfigError> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(source) => {
            return Err(ConfigError::Io {
                path: path.to_owned(),
                source,
            });
        }
    };
    let content = serde_saphyr::from_str::<Value>(&text)
        .map_err(|error| ValidationError::new("", format!("not valid YAML: {error}")));
    Ok(Some(File { text, content }))
}

/// Write beside, then rename: a reader sees the old file or the new one, never half.
fn write_atomically(path: &Path, text: &str) -> Result<(), ConfigError> {
    let io_error = |source| ConfigError::Io {
        path: path.to_owned(),
        source,
    };
    let folder = path.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(folder).map_err(io_error)?;
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    let temporary = folder.join(format!(".{name}.tmp"));
    let mut file = fs::File::create(&temporary).map_err(io_error)?;
    file.write_all(text.as_bytes()).map_err(io_error)?;
    // Else a power loss can leave the new name pointing at an empty file.
    file.sync_all().map_err(io_error)?;
    confined::rename(folder, &temporary, path).map_err(io_error)
}

#[cfg(test)]
mod tests {
    use bowerbird_core::id::LibraryId;
    use schemars::JsonSchema;
    use serde::{Deserialize, Serialize};
    use serde_json::json;
    use tempfile::TempDir;

    use super::*;

    /// A kind for these tests alone, shaped as simply as a kind can be.
    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    struct Library {
        path: PathBuf,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        key: Option<SecretName>,
    }

    impl ConfigKind for Library {
        const KEY: &'static str = "library";
        const FOLDER: &'static str = "libraries";
        type Id = LibraryId;

        fn validate(&self) -> Vec<ValidationError> {
            if self.path.is_absolute() {
                Vec::new()
            } else {
                vec![ValidationError::new("path", "must be absolute")]
            }
        }
    }

    fn store(dir: &TempDir) -> Store {
        Store::open(dir.path().join("bowerbird.db"), &[]).unwrap()
    }

    /// A key made in the folder on first use, as a fresh start makes one.
    fn new_config(dir: &TempDir) -> Config {
        let key = dir.path().join("key");
        let secrets = dir.path().join("secrets");
        fs::create_dir_all(&key).unwrap();
        fs::create_dir_all(&secrets).unwrap();
        let secrets = Secrets::open(&key, &secrets).unwrap();
        Config::new(
            dir.path().join("config"),
            store(dir),
            EventBus::default(),
            secrets,
        )
    }

    fn config(dir: &TempDir) -> (Config, KindReceiver<Library>) {
        let mut config = new_config(dir);
        let libraries = config.kind::<Library>().unwrap();
        (config, libraries)
    }

    fn change(id: &str, item: Option<Value>) -> Change {
        Change {
            kind: "library".into(),
            id: ConfigItemId::try_new(id).unwrap(),
            item,
        }
    }

    /// Plans, then applies with the plan's base, as an agent does.
    async fn apply(config: &Config, changes: Vec<Change>) -> Result<Applied, ConfigError> {
        let base = config.plan(changes.clone())?.base;
        config
            .apply(
                changes,
                base,
                &Caller::User(bowerbird_core::id::UserId::generate()),
            )
            .await
    }

    fn file(dir: &TempDir, id: &str) -> PathBuf {
        dir.path().join(format!("config/libraries/{id}.yaml"))
    }

    fn write(dir: &TempDir, id: &str, text: &str) {
        let path = file(dir, id);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    #[test]
    fn plan_names_the_bad_field_and_writes_nothing() {
        let dir = TempDir::new().unwrap();
        let (config, _) = config(&dir);
        let plan = config
            .plan(vec![
                change("films", Some(json!({"path": "relative"}))),
                change("shows", Some(json!({"path": "/s", "typo": 1}))),
                change("gone", None),
                Change {
                    kind: "nope".into(),
                    id: ConfigItemId::try_new("a").unwrap(),
                    item: Some(json!({})),
                },
            ])
            .unwrap();
        let errors: Vec<(&str, &str)> = plan
            .errors
            .iter()
            .map(|e| (e.id.as_str(), e.field.as_str()))
            .collect();
        assert_eq!(
            errors,
            vec![
                ("films", "path"),
                ("shows", "typo"),
                ("gone", ""),
                ("a", "")
            ]
        );
        assert!(!dir.path().join("config").exists(), "plan wrote files");
    }

    #[tokio::test]
    async fn apply_writes_records_and_notifies() {
        let dir = TempDir::new().unwrap();
        let (config, mut libraries) = config(&dir);
        let applied = apply(
            &config,
            vec![change("films", Some(json!({"path": "/media/films"})))],
        )
        .await
        .unwrap();
        assert!(applied.event_id.is_some(), "no Event recorded");
        assert_eq!(applied.changes[0].action, ConfigAction::Create);
        assert_eq!(applied.changes[0].diff, "+path: /media/films\n");
        assert!(libraries.has_changed().unwrap(), "receiver not notified");
        let snapshot = Arc::clone(&libraries.borrow_and_update());
        assert_eq!(
            snapshot[&LibraryId::new("films")].path,
            PathBuf::from("/media/films")
        );
        let got = config.get("library", "films").unwrap();
        assert_eq!(got.text, "path: /media/films\n");
        assert_eq!(got.item, Some(json!({"path": "/media/films"})));

        let plan = config
            .plan(vec![change("films", Some(json!({"path": "/pool/films"})))])
            .unwrap();
        assert_eq!(plan.changes[0].action, ConfigAction::Update);
        assert_eq!(plan.changes[0].fields[0].field, "path");
        assert_eq!(
            plan.changes[0].diff,
            "-path: /media/films\n+path: /pool/films\n"
        );

        let again = apply(
            &config,
            vec![change("films", Some(json!({"path": "/media/films"})))],
        )
        .await
        .unwrap();
        assert!(
            again.event_id.is_none(),
            "an unchanged item recorded an Event"
        );

        let refused = apply(&config, vec![change("films", Some(json!({"path": 5})))])
            .await
            .unwrap_err();
        assert!(matches!(refused, ConfigError::Invalid(_)), "{refused}");

        apply(&config, vec![change("films", None)]).await.unwrap();
        assert!(libraries.borrow().is_empty(), "delete not published");
        assert!(
            config.list(Some("library")).unwrap()[0].items.is_empty(),
            "file left behind"
        );
    }

    #[tokio::test]
    async fn a_stale_plan_is_refused_not_applied() {
        let dir = TempDir::new().unwrap();
        let (config, _) = config(&dir);
        write(&dir, "films", "path: /media/films\n");
        let changes = vec![change("films", Some(json!({"path": "/pool/films"})))];
        let plan = config.plan(changes.clone()).unwrap();
        // Someone else changes the file between plan and apply.
        write(&dir, "films", "path: /elsewhere\n");
        let refused = config
            .apply(
                changes.clone(),
                plan.base,
                &Caller::User(bowerbird_core::id::UserId::generate()),
            )
            .await
            .unwrap_err();
        assert!(matches!(refused, ConfigError::Conflict), "{refused}");
        assert_eq!(
            fs::read_to_string(file(&dir, "films")).unwrap(),
            "path: /elsewhere\n"
        );
        // A plan of a file not yet there goes stale once it appears, too.
        let plan = config
            .plan(vec![change("shows", Some(json!({"path": "/s"})))])
            .unwrap();
        write(&dir, "shows", "path: /other\n");
        let refused = config
            .apply(
                vec![change("shows", Some(json!({"path": "/s"})))],
                plan.base,
                &Caller::User(bowerbird_core::id::UserId::generate()),
            )
            .await
            .unwrap_err();
        assert!(matches!(refused, ConfigError::Conflict), "{refused}");
    }

    #[tokio::test]
    async fn the_event_names_who_applied() {
        let dir = TempDir::new().unwrap();
        let (config, _) = config(&dir);
        let changes = vec![change("films", Some(json!({"path": "/media/films"})))];
        let base = config.plan(changes.clone()).unwrap().base;
        let user = bowerbird_core::id::UserId::generate();
        config
            .apply(changes, base, &Caller::User(user.clone()))
            .await
            .unwrap();
        let events = config
            .store
            .call(|connection| event_log::after(connection, None, 10))
            .await
            .unwrap();
        let Event::ConfigApplied { by, changes } = &events[0].event else {
            panic!("not config_applied: {:?}", events[0].event);
        };
        assert_eq!(by, user.as_str());
        assert_eq!(changes[0].id.as_str(), "films");
    }

    #[tokio::test]
    async fn an_item_naming_an_unset_secret_waits_for_it() {
        let dir = TempDir::new().unwrap();
        write(&dir, "films", "path: /f\nkey: library.films.key\n");
        let (config, libraries) = config(&dir);
        assert!(libraries.borrow().is_empty(), "loaded without its Secret");
        let listed = config.get("library", "films").unwrap();
        assert_eq!(listed.errors[0].field, "key");
        assert!(
            listed.errors[0]
                .message
                .contains("library.films.key is not set"),
            "{:?}",
            listed.errors
        );
        let name = SecretName::try_new("library.films.key").unwrap();
        config
            .secrets()
            .set(
                name.clone(),
                bowerbird_secrets::Plaintext::new("hunter2".to_owned()),
            )
            .await
            .unwrap();
        config.refresh().unwrap();
        let loaded = &libraries.borrow()[&LibraryId::new("films")];
        assert_eq!(loaded.key.as_ref(), Some(&name));
        let found = config.item_secrets().unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].kind, found[0].field.as_str()), ("library", "key"));
    }

    #[tokio::test]
    async fn a_failed_write_leaves_the_old_file() {
        let dir = TempDir::new().unwrap();
        let (config, _) = config(&dir);
        write(&dir, "films", "path: /media/films\n");
        // The temporary file's name is taken by a folder, so creating it fails.
        fs::create_dir_all(dir.path().join("config/libraries/.films.yaml.tmp/x")).unwrap();
        let failed = apply(
            &config,
            vec![change("films", Some(json!({"path": "/pool/films"})))],
        )
        .await
        .unwrap_err();
        assert!(matches!(failed, ConfigError::Io { .. }), "{failed}");
        assert_eq!(
            fs::read_to_string(file(&dir, "films")).unwrap(),
            "path: /media/films\n"
        );
    }

    #[tokio::test]
    async fn a_rewrite_keeps_the_leading_comments_and_warns_of_the_rest() {
        let dir = TempDir::new().unwrap();
        let (config, _) = config(&dir);
        write(
            &dir,
            "films",
            "# Films on the pool.\n\npath: /media/films # old\n",
        );
        let changes = vec![change("films", Some(json!({"path": "/pool/films"})))];
        let plan = config.plan(changes.clone()).unwrap();
        assert!(plan.changes[0].comments_lost, "{plan:?}");
        apply(&config, changes).await.unwrap();
        assert_eq!(
            fs::read_to_string(file(&dir, "films")).unwrap(),
            "# Films on the pool.\n\npath: /pool/films\n"
        );
        let plan = config
            .plan(vec![change("films", Some(json!({"path": "/x"})))])
            .unwrap();
        assert!(!plan.changes[0].comments_lost, "{plan:?}");
    }

    #[test]
    fn multi_line_strings_are_written_as_blocks() {
        let text = render(&json!({"b": "one\ntwo\n", "a": 1}), "").unwrap();
        assert_eq!(text, "a: 1\nb: |\n  one\n  two\n");
    }

    #[test]
    fn kind_validated_refuses_in_plan_and_skips_on_load() {
        let dir = TempDir::new().unwrap();
        write(&dir, "ok", "path: /ok\n");
        write(&dir, "pool", "path: /pool\n");
        let mut config = new_config(&dir);
        let libraries = config
            .kind_validated(|library: &Library| {
                if library.path.starts_with("/pool") {
                    vec![ValidationError::new("path", "no pool")]
                } else {
                    Vec::new()
                }
            })
            .unwrap();
        let loaded: Vec<String> = libraries.borrow().keys().map(ToString::to_string).collect();
        assert_eq!(loaded, vec!["ok"]);
        let plan = config
            .plan(vec![change("more", Some(json!({"path": "/pool/more"})))])
            .unwrap();
        assert_eq!(plan.errors.len(), 1, "{:?}", plan.errors);
        assert_eq!(plan.errors[0].field, "path");
    }

    /// invariant 1, #309: one Library, under the id Bowerbird reads.
    #[test]
    fn a_library_under_another_id_is_refused_at_plan_and_load() {
        let dir = TempDir::new().unwrap();
        let library = "media_paths: {films: {path: /films}}\ndefault_media_path: films\n";
        for id in ["library", "films"] {
            let path = dir.path().join(format!("config/library/{id}.yaml"));
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, library).unwrap();
        }
        let mut config = new_config(&dir);
        let libraries = config.kind::<bowerbird_core::Library>().unwrap();
        let loaded: Vec<String> = libraries.borrow().keys().map(ToString::to_string).collect();
        assert_eq!(loaded, ["library"]);
        let item =
            json!({"media_paths": {"films": {"path": "/films"}}, "default_media_path": "films"});
        let changes = |id: &str| {
            vec![Change {
                kind: "library".into(),
                id: ConfigItemId::try_new(id).unwrap(),
                item: Some(item.clone()),
            }]
        };
        let plan = config.plan(changes("films")).unwrap();
        assert_eq!(
            plan.errors
                .iter()
                .map(|e| e.message.as_str())
                .collect::<Vec<_>>(),
            ["there is one Library and its id is `library`; write this item as `library`"]
        );
        assert_eq!(config.plan(changes("library")).unwrap().errors.len(), 0);
    }

    /// #652: an upgrade that removes or renames a field does not turn the item off.
    #[test]
    fn an_unknown_key_is_left_out_and_reported_and_a_wrong_type_still_refuses() {
        let dir = TempDir::new().unwrap();
        write(&dir, "films", "path: /films\nold_name: 1\n");
        write(&dir, "shows", "path: [1]\nold_name: 1\n");
        let (config, libraries) = config(&dir);
        let loaded: Vec<String> = libraries.borrow().keys().map(ToString::to_string).collect();
        assert_eq!(loaded, ["films"]);
        let films = config.get("library", "films").unwrap();
        assert_eq!(
            (films.errors, films.unknown),
            (vec![], vec!["old_name".to_owned()])
        );
        let shows = config.get("library", "shows").unwrap();
        assert_eq!(shows.errors[0].field, "path", "{:?}", shows.errors);
    }

    #[tokio::test]
    async fn apply_keeps_an_unknown_key_until_a_change_leaves_it_out() {
        let dir = TempDir::new().unwrap();
        write(&dir, "films", "old_name: 1\npath: /films\n");
        let (config, _) = config(&dir);
        apply(
            &config,
            vec![change(
                "films",
                Some(json!({"path": "/pool/films", "old_name": 1})),
            )],
        )
        .await
        .unwrap();
        assert_eq!(
            fs::read_to_string(file(&dir, "films")).unwrap(),
            "old_name: 1\npath: /pool/films\n"
        );
        // A key the file does not have yet is a typo.
        let plan = config
            .plan(vec![change(
                "films",
                Some(json!({"path": "/pool/films", "old_name": 1, "pth": "/x"})),
            )])
            .unwrap();
        let refused: Vec<&str> = plan.errors.iter().map(|e| e.field.as_str()).collect();
        assert_eq!(refused, ["pth"]);
        apply(
            &config,
            vec![change("films", Some(json!({"path": "/pool/films"})))],
        )
        .await
        .unwrap();
        assert_eq!(
            fs::read_to_string(file(&dir, "films")).unwrap(),
            "path: /pool/films\n"
        );
    }

    /// #692: a kept key moves with its Level; the plan matches it without the index.
    #[tokio::test]
    async fn a_kept_unknown_key_survives_its_list_item_moving() {
        use bowerbird_core::profile::Profile;

        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config/profiles/films.yaml");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(
            &path,
            "levels:\n- resolution: 2160p\n- resolution: 1080p\n  old_size: 4\n",
        )
        .unwrap();
        let mut config = new_config(&dir);
        let _profiles = config.kind::<Profile>().unwrap();
        let profile = |item: Value| Change {
            kind: "profile".into(),
            id: ConfigItemId::try_new("films").unwrap(),
            item: Some(item),
        };
        let refused = |item: Value| -> Vec<String> {
            let plan = config.plan(vec![profile(item)]).unwrap();
            plan.errors.into_iter().map(|e| e.field).collect()
        };
        let reordered = json!({"levels": [
            {"resolution": "1080p", "old_size": 4},
            {"resolution": "2160p"},
        ]});
        assert_eq!(refused(reordered.clone()), Vec::<String>::new());
        assert_eq!(
            refused(json!({"levels": [
                {"resolution": "1080p", "old_size": 4},
                {"resolution": "2160p", "old_sise": 4},
            ]})),
            ["levels.1.old_sise"]
        );
        apply(&config, vec![profile(reordered)]).await.unwrap();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "levels:\n- old_size: 4\n  resolution: 1080p\n- resolution: 2160p\n"
        );
        let removed = json!({"levels": [{"resolution": "2160p"}]});
        assert_eq!(refused(removed.clone()), Vec::<String>::new());
        apply(&config, vec![profile(removed)]).await.unwrap();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "levels:\n- resolution: 2160p\n"
        );
    }

    #[test]
    fn invalid_files_are_listed_but_not_loaded() {
        let dir = TempDir::new().unwrap();
        write(&dir, "good", "path: /good\n");
        write(&dir, "bad", "path: [\n");
        write(&dir, "Upper", "path: /upper\n");
        fs::write(dir.path().join("config/libraries/notes.txt"), "ignored").unwrap();
        let (config, libraries) = config(&dir);
        let loaded: Vec<String> = libraries.borrow().keys().map(ToString::to_string).collect();
        assert_eq!(loaded, vec!["good"]);
        let kinds = config.list(None).unwrap();
        assert_eq!(kinds.len(), 1);
        assert_eq!(kinds[0].folder, "libraries");
        let items = &kinds[0].items;
        assert_eq!(items.len(), 2, "{items:?}");
        assert_eq!(items[0].id.as_str(), "bad");
        assert_eq!(items[0].text, "path: [\n");
        assert!(
            !items[0].errors.is_empty(),
            "bad YAML listed without errors"
        );
        assert!(items[1].errors.is_empty(), "{:?}", items[1].errors);
    }
}
