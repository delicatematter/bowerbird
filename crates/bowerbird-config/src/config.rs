use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bowerbird_core::EventBus;
use bowerbird_core::id::{ConfigItemId, EventId};
use bowerbird_core::{
    ConfigAction, ConfigChange, ConfigKind, ErrorKind, Event, OperationError, ValidationError,
};
use bowerbird_store::{Store, StoreError, event_log};
use rusqlite::Connection;
use schemars::JsonSchema;
use schemars::generate::SchemaSettings;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::watch;

use crate::config_settings::ConfigSettings;
use crate::diff::{FieldDiff, diff};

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
    #[error("{}: {source}", path.display())]
    Io { path: PathBuf, source: io::Error },
    #[error("cannot write config item as YAML: {0}")]
    Serialize(String),
    #[error(transparent)]
    Store(#[from] StoreError),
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
                    .with_hint("config_schema lists every kind")
            }
            ConfigError::Invalid(_) => Self::new(ErrorKind::InvalidInput, error.to_string())
                .with_hint(
                    "config_plan shows every error without writing; config_schema has the schema",
                ),
            ConfigError::Io { .. } => Self::new(ErrorKind::Unavailable, error.to_string())
                .with_hint("check that the config directory in settings exists and is writable"),
            ConfigError::Store(error) => error.into(),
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
    #[serde(skip)]
    item: Option<Value>,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Applied {
    /// The `config_applied` Event in the event log; absent when nothing changed.
    pub event_id: Option<EventId>,
    pub changes: Vec<PlannedChange>,
}

/// One file as it is on disk.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Item {
    pub id: ConfigItemId,
    /// Absent when the file is not valid YAML.
    pub item: Option<Value>,
    /// Non-empty when the running process ignores this file.
    pub errors: Vec<ValidationError>,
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

    /// Blocks on file I/O.
    pub fn list(&self, kind: &str) -> Result<Vec<Item>, ConfigError> {
        let any = self.lookup(kind)?;
        let files = read_folder(&self.dir.join(any.folder()))?;
        Ok(files
            .into_iter()
            .map(|file| item(any.as_ref(), file))
            .collect())
    }

    /// Blocks on file I/O.
    pub fn get(&self, kind: &str, id: &str) -> Result<Item, ConfigError> {
        let any = self.lookup(kind)?;
        let not_found = || ConfigError::NotFound {
            kind: kind.to_owned(),
            id: id.to_owned(),
        };
        let id = ConfigItemId::try_new(id).map_err(|_| not_found())?;
        let content = read_file(&self.path(any.as_ref(), &id))?.ok_or_else(not_found)?;
        Ok(item(any.as_ref(), File { id, content }))
    }

    /// Diffs `changes` against the files and validates them; writes nothing. Blocks on
    /// file I/O.
    pub fn plan(&self, changes: Vec<Change>) -> Result<Plan, ConfigError> {
        let mut plan = Plan {
            changes: Vec::new(),
            errors: Vec::new(),
        };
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
            // An unparseable file is still there to replace or delete.
            let before = read_file(&self.path(any.as_ref(), &change.id))?
                .map(|content| content.unwrap_or(Value::Null));
            if let Some(item) = &change.item {
                for invalid in any.check(item) {
                    plan.errors.push(error(&invalid.field, invalid.message));
                }
            }
            let action = match (&before, &change.item) {
                (None, None) => {
                    plan.errors
                        .push(error("", "no such item to delete".to_owned()));
                    continue;
                }
                (None, Some(_)) => ConfigAction::Create,
                (Some(_), Some(_)) => ConfigAction::Update,
                (Some(_), None) => ConfigAction::Delete,
            };
            let fields = diff(before.as_ref(), change.item.as_ref());
            if fields.is_empty() {
                continue;
            }
            plan.changes.push(PlannedChange {
                kind: change.kind,
                id: change.id,
                action,
                fields,
                item: change.item,
            });
        }
        Ok(plan)
    }

    /// Plans, then writes each file atomically and records a `config_applied` Event in the
    /// same transaction, then hands every changed kind's items to its receivers. Refuses
    /// the whole change if the plan has any error.
    pub async fn apply(&self, changes: Vec<Change>) -> Result<Applied, ConfigError> {
        let config = self.clone();
        // Inside the store's call so applies run one at a time and the plan cannot go
        // stale before the write.
        self.store
            .call(move |connection| Ok(config.apply_blocking(connection, changes)))
            .await?
    }

    fn apply_blocking(
        &self,
        connection: &mut Connection,
        changes: Vec<Change>,
    ) -> Result<Applied, ConfigError> {
        let plan = self.plan(changes)?;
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
            match &change.item {
                Some(item) => write_atomically(&path, item)?,
                None => fs::remove_file(&path).map_err(|source| ConfigError::Io {
                    path: path.clone(),
                    source,
                })?,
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
    fn check(&self, item: &Value) -> Vec<ValidationError>;
    fn publish(&self, files: &[File]);
}

type Validate<K> = Box<dyn Fn(&K) -> Vec<ValidationError> + Send + Sync>;

struct TypedKind<K: ConfigKind> {
    sender: watch::Sender<Arc<BTreeMap<K::Id, K>>>,
    validate: Validate<K>,
}

impl<K: ConfigKind> TypedKind<K> {
    fn parse(&self, item: &Value) -> Result<K, Vec<ValidationError>> {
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
        SchemaSettings::draft2020_12()
            .into_generator()
            .into_root_schema_for::<K>()
            .to_value()
    }

    fn check(&self, item: &Value) -> Vec<ValidationError> {
        self.parse(item).err().unwrap_or_default()
    }

    fn publish(&self, files: &[File]) {
        let mut items = BTreeMap::new();
        for file in files {
            let parsed = match &file.content {
                Ok(content) => self.parse(content),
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
    /// The YAML as JSON, or why it does not parse.
    content: Result<Value, ValidationError>,
}

fn item(any: &dyn AnyKind, file: File) -> Item {
    match file.content {
        Ok(content) => Item {
            errors: any.check(&content),
            id: file.id,
            item: Some(content),
        },
        Err(error) => Item {
            id: file.id,
            item: None,
            errors: vec![error],
        },
    }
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
        if let Some(content) = read_file(&path)? {
            files.push(File { id, content });
        }
    }
    files.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(files)
}

/// `None` when the file does not exist.
fn read_file(path: &Path) -> Result<Option<Result<Value, ValidationError>>, ConfigError> {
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
    Ok(Some(serde_saphyr::from_str::<Value>(&text).map_err(
        |error| ValidationError::new("", format!("not valid YAML: {error}")),
    )))
}

/// Write beside, then rename: a reader sees the old file or the new one, never half.
fn write_atomically(path: &Path, item: &Value) -> Result<(), ConfigError> {
    let io_error = |source| ConfigError::Io {
        path: path.to_owned(),
        source,
    };
    let text =
        serde_saphyr::to_string(item).map_err(|error| ConfigError::Serialize(error.to_string()))?;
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
    fs::rename(&temporary, path).map_err(io_error)
}

#[cfg(test)]
mod tests {
    use bowerbird_core::id::LibraryId;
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

    fn config(dir: &TempDir) -> (Config, KindReceiver<Library>) {
        let store = Store::new(
            StoreSettings {
                path: dir.path().join("bowerbird.db"),
            },
            &[],
        );
        let settings = ConfigSettings {
            dir: dir.path().join("config"),
        };
        let mut config = Config::new(settings, store, EventBus::default());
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
        let applied = config
            .apply(vec![change("films", Some(json!({"path": "/media/films"})))])
            .await
            .unwrap();
        assert!(applied.event_id.is_some(), "no Event recorded");
        assert_eq!(applied.changes[0].action, ConfigAction::Create);
        assert!(libraries.has_changed().unwrap(), "receiver not notified");
        let snapshot = Arc::clone(&libraries.borrow_and_update());
        assert_eq!(
            snapshot[&LibraryId::new("films")].path,
            PathBuf::from("/media/films")
        );

        let plan = config
            .plan(vec![change("films", Some(json!({"path": "/pool/films"})))])
            .unwrap();
        assert_eq!(plan.changes[0].action, ConfigAction::Update);
        assert_eq!(plan.changes[0].fields[0].field, "path");

        let again = config
            .apply(vec![change("films", Some(json!({"path": "/media/films"})))])
            .await
            .unwrap();
        assert!(
            again.event_id.is_none(),
            "an unchanged item recorded an Event"
        );

        let refused = config
            .apply(vec![change("films", Some(json!({"path": 5})))])
            .await
            .unwrap_err();
        assert!(matches!(refused, ConfigError::Invalid(_)), "{refused}");

        config.apply(vec![change("films", None)]).await.unwrap();
        assert!(libraries.borrow().is_empty(), "delete not published");
        assert!(
            config.list("library").unwrap().is_empty(),
            "file left behind"
        );
    }

    #[test]
    fn kind_validated_refuses_in_plan_and_skips_on_load() {
        let dir = TempDir::new().unwrap();
        let folder = dir.path().join("config/libraries");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("ok.yaml"), "path: /ok\n").unwrap();
        fs::write(folder.join("pool.yaml"), "path: /pool\n").unwrap();
        let store = Store::new(
            StoreSettings {
                path: dir.path().join("bowerbird.db"),
            },
            &[],
        );
        let settings = ConfigSettings {
            dir: dir.path().join("config"),
        };
        let mut config = Config::new(settings, store, EventBus::default());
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

    #[test]
    fn invalid_files_are_listed_but_not_loaded() {
        let dir = TempDir::new().unwrap();
        let folder = dir.path().join("config/libraries");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("good.yaml"), "path: /good\n").unwrap();
        fs::write(folder.join("bad.yaml"), "path: [\n").unwrap();
        fs::write(folder.join("notes.txt"), "ignored").unwrap();
        fs::write(folder.join("Upper.yaml"), "path: /upper\n").unwrap();
        let (config, libraries) = config(&dir);
        let loaded: Vec<String> = libraries.borrow().keys().map(ToString::to_string).collect();
        assert_eq!(loaded, vec!["good"]);
        let items = config.list("library").unwrap();
        assert_eq!(items.len(), 2, "{items:?}");
        assert_eq!(items[0].id.as_str(), "bad");
        assert!(
            !items[0].errors.is_empty(),
            "bad YAML listed without errors"
        );
        assert!(items[1].errors.is_empty(), "{:?}", items[1].errors);
    }
}
