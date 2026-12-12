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
use bowerbird_settings::{Prepared, SaveError, SavedSettings, SecretRef};
use bowerbird_store::{Store, StoreError, event_log};
use rusqlite::Connection;
use schemars::JsonSchema;
use schemars::generate::SchemaSettings;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest as _, Sha256};
use tokio::sync::watch;

use crate::config_settings::ConfigSettings;
use crate::diff::{FieldDiff, diff};
use crate::text_diff::text_diff;

const EXTENSION: &str = "yaml";

/// Stands in for a value that was a secret given where its reference belongs.
const WITHHELD: &str = "(withheld: a secret's value)";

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
                .with_hint("check that the config directory in settings exists and is writable"),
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
    /// unchanged lines left out. Empty when a secret's value would show in it.
    pub diff: String,
    /// What the rewrite loses, such as comments in a hand-written file.
    pub warnings: Vec<String>,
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
    /// The file as written. Absent when it holds a secret's value instead of a reference.
    pub text: Option<String>,
    /// Non-empty when the running process ignores this file.
    pub errors: Vec<ValidationError>,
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
    kinds: BTreeMap<&'static str, Arc<dyn AnyKind>>,
}

impl Config {
    pub fn new(settings: ConfigSettings, store: Store, bus: EventBus) -> Self {
        Self {
            dir: settings.dir,
            store,
            bus,
            kinds: BTreeMap::new(),
        }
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
        let kind: Arc<dyn AnyKind> = Arc::new(TypedKind::<K> {
            sender,
            validate: Box::new(validate),
            secret_keys: secret_keys(&schema_for::<K>()),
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
                    .map(|file| item(any.as_ref(), file))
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
        let FileText { text, content } =
            read_file(&self.path(any.as_ref(), &id))?.ok_or_else(not_found)?;
        Ok(item(any.as_ref(), File { id, text, content }))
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
        for mut change in changes {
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
            let mut withheld = false;
            if let Some(item) = &mut change.item {
                for invalid in any.check(&change.id, item) {
                    plan.errors.push(error(&invalid.field, invalid.message));
                }
                withheld = withhold_secrets(any.secret_keys(), item);
            }
            // A hand-written file can hold a secret's value too.
            let (before_text, before_item) = match before {
                Some(FileText {
                    text,
                    content: Ok(mut content),
                }) => {
                    withheld |= withhold_secrets(any.secret_keys(), &mut content);
                    (Some(text), Some(content))
                }
                // An unparseable file is still there to replace or delete.
                Some(FileText {
                    text,
                    content: Err(_),
                }) => {
                    withheld |= names_secret(any.secret_keys(), &text);
                    (Some(text), Some(Value::Null))
                }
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
            let mut warnings = Vec::new();
            if action == ConfigAction::Update && has_comments(after_header(&before_text)) {
                warnings.push(
                    "the file's comments below its top are lost: Bowerbird rewrites the whole file and keeps only the comment block it starts with".to_owned(),
                );
            }
            plan.changes.push(PlannedChange {
                kind: change.kind,
                id: change.id,
                action,
                fields,
                diff: if withheld {
                    String::new()
                } else {
                    text_diff(&before_text, text.as_deref().unwrap_or_default())
                },
                warnings,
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
    fn secret_keys(&self) -> &SecretKeys;
    fn publish(&self, files: &[File]);
}

type Validate<K> = Box<dyn Fn(&K) -> Vec<ValidationError> + Send + Sync>;

struct TypedKind<K: ConfigKind> {
    sender: watch::Sender<Arc<BTreeMap<K::Id, K>>>,
    validate: Validate<K>,
    secret_keys: SecretKeys,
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
        let moved: Vec<ValidationError> = K::MOVED
            .iter()
            .filter(|(key, _)| item.get(key).is_some())
            .map(|(key, to)| ValidationError::new(*key, *to))
            .collect();
        if !moved.is_empty() {
            return Err(moved);
        }
        let parsed: K = serde_path_to_error::deserialize(item).map_err(|error| {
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
        schema_for::<K>()
    }

    fn check(&self, id: &ConfigItemId, item: &Value) -> Vec<ValidationError> {
        self.parse(id, item).err().unwrap_or_default()
    }

    fn secret_keys(&self) -> &SecretKeys {
        &self.secret_keys
    }

    fn publish(&self, files: &[File]) {
        let mut items = BTreeMap::new();
        for file in files {
            let parsed = match &file.content {
                Ok(content) => self.parse(&file.id, content),
                Err(error) => Err(vec![error.clone()]),
            };
            match parsed {
                Ok(item) => {
                    items.insert(K::Id::from(file.id.clone()), item);
                }
                Err(errors) => {
                    for error in errors {
                        tracing::warn!(
                            kind = K::KEY,
                            id = file.id.as_str(),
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

struct File {
    id: ConfigItemId,
    text: String,
    /// The YAML as JSON, or why it does not parse.
    content: Result<Value, ValidationError>,
}

fn item(any: &dyn AnyKind, file: File) -> Item {
    match file.content {
        Ok(mut content) => {
            let errors = any.check(&file.id, &content);
            let withheld = withhold_secrets(any.secret_keys(), &mut content);
            Item {
                id: file.id,
                item: Some(content),
                text: (!withheld).then_some(file.text),
                errors,
            }
        }
        Err(mut error) => {
            let withheld = names_secret(any.secret_keys(), &file.text);
            if withheld {
                // The parser quotes the lines around the error; its first line keeps the
                // position and the reason.
                error
                    .message
                    .truncate(error.message.find('\n').unwrap_or(error.message.len()));
            }
            Item {
                id: file.id,
                item: None,
                text: (!withheld).then_some(file.text),
                errors: vec![error],
            }
        }
    }
}

/// Property names, lowercase, whose values are Secrets.
#[derive(Debug, Default)]
struct SecretKeys {
    /// The value is a Secret.
    values: BTreeSet<String>,
    /// The value maps any name to a Secret, as a webhook sink's `headers`.
    maps: BTreeSet<String>,
}

impl SecretKeys {
    fn contains(&self, key: &str) -> bool {
        self.values.contains(key) || self.maps.contains(key)
    }
}

/// Every property name, at any depth, whose schema is a Secret's or a map of them. Taken
/// from the schema because parsing stops at its first error, which can hide a Secret's
/// refusal.
fn secret_keys(schema: &Value) -> SecretKeys {
    let mut keys = SecretKeys::default();
    collect_secret_keys(schema, &mut keys);
    keys
}

fn collect_secret_keys(schema: &Value, keys: &mut SecretKeys) {
    match schema {
        Value::Object(object) => {
            if let Some(Value::Object(properties)) = object.get("properties") {
                for (key, property) in properties {
                    if is_secret_schema(property) {
                        keys.values.insert(key.to_lowercase());
                    } else if property
                        .get("additionalProperties")
                        .is_some_and(is_secret_schema)
                    {
                        keys.maps.insert(key.to_lowercase());
                    }
                }
            }
            object
                .values()
                .for_each(|value| collect_secret_keys(value, keys));
        }
        Value::Array(values) => values
            .iter()
            .for_each(|value| collect_secret_keys(value, keys)),
        _ => {}
    }
}

/// A `$ref` to `SecretRef`, also inside the `anyOf` an `Option` makes.
fn is_secret_schema(schema: &Value) -> bool {
    let secret_ref = format!("/{}", SecretRef::schema_name());
    let is_ref = |schema: &Value| {
        schema
            .get("$ref")
            .and_then(Value::as_str)
            .is_some_and(|target| target.ends_with(&secret_ref))
    };
    is_ref(schema)
        || ["anyOf", "oneOf", "allOf"].iter().any(|combinator| {
            schema
                .get(combinator)
                .and_then(Value::as_array)
                .is_some_and(|schemas| schemas.iter().any(is_ref))
        })
}

/// Replaces each value under a secret key that is not a reference and says whether there
/// was one, so the caller holds back the text too. Case-blind, to catch a mistyped `API_KEY`.
fn withhold_secrets(keys: &SecretKeys, value: &mut Value) -> bool {
    let mut withheld = false;
    match value {
        Value::Object(object) => {
            for (key, value) in object.iter_mut() {
                let key = key.to_lowercase();
                if keys.maps.contains(&key)
                    && let Value::Object(map) = value
                {
                    for value in map.values_mut() {
                        if !is_reference(value) {
                            *value = Value::String(WITHHELD.to_owned());
                            withheld = true;
                        }
                    }
                } else if keys.contains(&key) && !is_reference(value) {
                    *value = Value::String(WITHHELD.to_owned());
                    withheld = true;
                } else {
                    withheld |= withhold_secrets(keys, value);
                }
            }
        }
        Value::Array(values) => {
            for value in values {
                withheld |= withhold_secrets(keys, value);
            }
        }
        _ => {}
    }
    withheld
}

/// `{env: NAME}`, `{file: PATH}`, or null for a secret left out.
fn is_reference(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::Object(object) => {
            object.len() == 1
                && ["env", "file"]
                    .iter()
                    .any(|key| object.get(*key).is_some_and(Value::is_string))
        }
        _ => false,
    }
}

/// Whether text that does not parse has a line keyed by a secret key; its value cannot be
/// told from a reference then, so the text is held back.
fn names_secret(keys: &SecretKeys, text: &str) -> bool {
    text.lines().any(|line| {
        let line = line.trim_start().trim_start_matches(['-', ' ', '"', '\'']);
        line.split_once(':').is_some_and(|(key, _)| {
            keys.contains(&key.trim_end_matches(['"', '\'', ' ']).to_lowercase())
        })
    })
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
fn read_folder(folder: &Path) -> Result<Vec<File>, ConfigError> {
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
        if let Some(FileText { text, content }) = read_file(&path)? {
            files.push(File { id, text, content });
        }
    }
    files.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(files)
}

struct FileText {
    text: String,
    /// The YAML as JSON, or why it does not parse.
    content: Result<Value, ValidationError>,
}

/// `None` when the file does not exist.
fn read_file(path: &Path) -> Result<Option<FileText>, ConfigError> {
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
    Ok(Some(FileText { text, content }))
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
    use bowerbird_settings::Secret;
    use bowerbird_store::StoreSettings;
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
        key: Option<Secret>,
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        headers: BTreeMap<String, Secret>,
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
        Store::new(
            StoreSettings {
                path: dir.path().join("bowerbird.db"),
            },
            &[],
        )
    }

    fn config(dir: &TempDir) -> (Config, KindReceiver<Library>) {
        let settings = ConfigSettings {
            dir: dir.path().join("config"),
        };
        let mut config = Config::new(settings, store(dir), EventBus::default());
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
        config.apply(changes, base, &Caller::Local).await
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
        assert!(
            plan.errors[1].message.contains("typo"),
            "{:?}",
            plan.errors[1]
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
        assert_eq!(got.text.as_deref(), Some("path: /media/films\n"));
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
            .apply(changes.clone(), plan.base, &Caller::Local)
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
                &Caller::Local,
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
        let by = Caller::Webhook {
            name: "deploy".to_owned(),
        };
        config.apply(changes, base, &by).await.unwrap();
        let events = config
            .store
            .call(|connection| event_log::after(connection, None, 10))
            .await
            .unwrap();
        let Event::ConfigApplied { by, changes } = &events[0].event else {
            panic!("not config_applied: {:?}", events[0].event);
        };
        assert_eq!(by, "webhook deploy");
        assert_eq!(changes[0].id.as_str(), "films");
    }

    #[test]
    fn a_secret_value_is_refused_and_never_shown() {
        let dir = TempDir::new().unwrap();
        let (config, _) = config(&dir);
        write(&dir, "old", "path: /old\nkey: hunter1\n");
        let plan = config
            .plan(vec![
                change("films", Some(json!({"path": "/f", "key": "hunter2"}))),
                change("old", Some(json!({"path": "/old", "key": "hunter3"}))),
            ])
            .unwrap();
        assert_eq!(plan.errors.len(), 2, "{:?}", plan.errors);
        assert_eq!(plan.errors[0].field, "key");
        assert!(
            plan.errors[0].message.contains("{env: NAME}"),
            "the refusal must say how to give a reference: {}",
            plan.errors[0].message
        );
        let shown = serde_json::to_string(&plan).unwrap();
        for value in ["hunter1", "hunter2", "hunter3"] {
            assert!(!shown.contains(value), "{value} in the plan: {shown}");
        }
        let listed = serde_json::to_string(&config.list(None).unwrap()).unwrap();
        assert!(!listed.contains("hunter1"), "{listed}");
        let old = config.get("library", "old").unwrap();
        assert!(old.text.is_none(), "text with a secret's value shown");
    }

    #[test]
    fn a_secret_value_is_withheld_behind_another_error() {
        let dir = TempDir::new().unwrap();
        let (config, _) = config(&dir);
        // `PATH` sorts before `key` and fails first, so `key` is never parsed.
        write(&dir, "typo", "PATH: /t\nkey: hunter1\n");
        write(&dir, "broken", "key: hunter2\npath: [\n");
        write(&dir, "shouted", "path: /s\nKEY: hunter3\n");
        let plan = config
            .plan(vec![
                change("typo", Some(json!({"PATH": "/t", "key": "hunter4"}))),
                change("broken", None),
            ])
            .unwrap();
        let shown = serde_json::to_string(&plan).unwrap();
        let listed = serde_json::to_string(&config.list(None).unwrap()).unwrap();
        let got = serde_json::to_string(&config.get("library", "broken").unwrap()).unwrap();
        for shown in [shown, listed, got] {
            for value in ["hunter1", "hunter2", "hunter3", "hunter4"] {
                assert!(!shown.contains(value), "{value} shown: {shown}");
            }
        }
    }

    #[test]
    fn a_secret_value_in_a_map_of_secrets_is_withheld() {
        let dir = TempDir::new().unwrap();
        let (config, _) = config(&dir);
        write(&dir, "old", "path: /old\nheaders:\n  X-Key: hunter1\n");
        let plan = config
            .plan(vec![change(
                "films",
                Some(json!({"path": "/f", "headers": {
                    "Authorization": "Bearer hunter2",
                    "X-Ref": {"env": "SOME_KEY"},
                }})),
            )])
            .unwrap();
        let shown = serde_json::to_string(&plan).unwrap();
        assert!(!shown.contains("hunter2"), "{shown}");
        assert!(shown.contains("SOME_KEY"), "a reference is shown: {shown}");
        let got = serde_json::to_string(&config.get("library", "old").unwrap()).unwrap();
        assert!(!got.contains("hunter1"), "{got}");
    }

    #[test]
    fn a_reference_is_shown() {
        let dir = TempDir::new().unwrap();
        let (config, _) = config(&dir);
        write(&dir, "films", "path: /f\nkey:\n  env: FILMS_KEY\n");
        let got = config.get("library", "films").unwrap();
        assert_eq!(
            got.item,
            Some(json!({"path": "/f", "key": {"env": "FILMS_KEY"}}))
        );
        assert!(got.text.is_some(), "a reference's text held back");
    }

    #[tokio::test]
    async fn a_secret_reference_is_written_as_the_reference() {
        let dir = TempDir::new().unwrap();
        let (config, libraries) = config(&dir);
        let secret = dir.path().join("key");
        fs::write(&secret, "hunter2\n").unwrap();
        let item = json!({"path": "/f", "key": {"file": secret}});
        apply(&config, vec![change("films", Some(item))])
            .await
            .unwrap();
        let text = fs::read_to_string(file(&dir, "films")).unwrap();
        assert!(!text.contains("hunter2"), "{text}");
        assert!(text.contains("file:"), "{text}");
        let loaded = &libraries.borrow()[&LibraryId::new("films")];
        assert_eq!(loaded.key.as_ref().map(Secret::expose), Some("hunter2"));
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
            "# Films on pool.\n\npath: /media/films # old\n",
        );
        let changes = vec![change("films", Some(json!({"path": "/pool/films"})))];
        let plan = config.plan(changes.clone()).unwrap();
        assert_eq!(plan.changes[0].warnings.len(), 1, "{plan:?}");
        apply(&config, changes).await.unwrap();
        assert_eq!(
            fs::read_to_string(file(&dir, "films")).unwrap(),
            "# Films on pool.\n\npath: /pool/films\n"
        );
        let plan = config
            .plan(vec![change("films", Some(json!({"path": "/x"})))])
            .unwrap();
        assert!(plan.changes[0].warnings.is_empty(), "{plan:?}");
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
        let settings = ConfigSettings {
            dir: dir.path().join("config"),
        };
        let mut config = Config::new(settings, store(&dir), EventBus::default());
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
        let library = "roots: {films: {path: /films}}\ndefault_root: films\n";
        for id in ["library", "films"] {
            let path = dir.path().join(format!("config/library/{id}.yaml"));
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, library).unwrap();
        }
        let settings = ConfigSettings {
            dir: dir.path().join("config"),
        };
        let mut config = Config::new(settings, store(&dir), EventBus::default());
        let libraries = config.kind::<bowerbird_core::Library>().unwrap();
        let loaded: Vec<String> = libraries.borrow().keys().map(ToString::to_string).collect();
        assert_eq!(loaded, ["library"]);
        let item = json!({"roots": {"films": {"path": "/films"}}, "default_root": "films"});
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
        assert_eq!(items[0].text.as_deref(), Some("path: [\n"));
        assert!(
            !items[0].errors.is_empty(),
            "bad YAML listed without errors"
        );
        assert!(items[1].errors.is_empty(), "{:?}", items[1].errors);
    }
}
