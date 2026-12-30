use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::{
    Field, Prepared, SaveError, SavedSettings, UnknownKey, drop_secret_values, drop_unknown,
    fields_of, item_errors, message_without_value, take_own_secrets,
};
use bowerbird_core::EventBus;
use bowerbird_core::config::{ChangedValue, changed_values, foreign_secrets, nests};
use bowerbird_core::confined;
use bowerbird_core::id::ConfigItemId;
use bowerbird_core::store::{Store, StoreError, event_log};
use bowerbird_core::{
    Caller, ConfigAction, ConfigChange, ConfigKind, ErrorKind, Event, InSave, OperationError,
    SaveItems, ValidationError,
};
use bowerbird_secrets::{Plaintext, SecretName, Secrets, SecretsError};
use rusqlite::Connection;
use schemars::JsonSchema;
use schemars::generate::SchemaSettings;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use tokio::sync::watch;

use crate::config::merge::{CHANGED_SINCE, merge};
use crate::config::operations::SaveNote;
use crate::config::secret_address::{MOVED, moved};
use crate::config::secret_fields::secret_fields;

const EXTENSION: &str = "yaml";
/// Why a field naming no set Secret is refused. It never repeats the name: many keys fit
/// a name's pattern, and this is most likely the Secret's value typed where its name goes.
pub(crate) const UNSET_SECRET: &str = "Secret is not set";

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
    #[error("{} and {} both exist: keep one", old.display(), new.display())]
    Both { old: PathBuf, new: PathBuf },
    /// Refuses the start.
    #[error("{}", (.0.iter()).map(|(path, unknown)| format!("file {}: {unknown}", path.display())).collect::<Vec<_>>().join("; "))]
    UnknownKeys(Vec<(PathBuf, UnknownKey)>),
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Settings(#[from] SaveError),
    #[error(transparent)]
    Secrets(#[from] SecretsError),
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
                .with_hint("config_schema has each kind's fields"),
            ConfigError::Io { .. } => Self::new(ErrorKind::Unavailable, error.to_string())
                .with_hint("check that the state folder exists and is writable"),
            ConfigError::Store(error) => error.into(),
            ConfigError::Settings(error) => error.into(),
            ConfigError::Secrets(error) => error.into(),
            ConfigError::Duplicate(_)
            | ConfigError::Serialize(_)
            | ConfigError::Both { .. }
            | ConfigError::UnknownKeys(_) => Self::new(ErrorKind::Internal, error.to_string()),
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

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Change {
    pub kind: String,
    pub id: ConfigItemId,
    /// The whole item. Null deletes it.
    pub item: Option<Value>,
    /// The item as you read it: only your edits are saved, and one of a part changed since is
    /// refused. Without it, `item` replaces the whole.
    #[serde(default)]
    pub was: Option<Value>,
    /// The profile's id until now: its titles move to `id`.
    #[serde(default)]
    pub renamed_from: Option<ConfigItemId>,
}

impl Change {
    /// The id its `was` was read under.
    fn read_as(&self) -> &ConfigItemId {
        self.renamed_from.as_ref().unwrap_or(&self.id)
    }
}

/// An item a save wrote, or would with `plan`.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Written {
    pub kind: String,
    pub id: ConfigItemId,
    pub action: ConfigAction,
    #[serde(skip)]
    item: Option<Value>,
    #[serde(skip)]
    deleted_name: Option<String>,
    /// The new file; absent for a delete.
    #[serde(skip)]
    text: Option<String>,
    /// Each field an update changed. Empty for a create and a delete.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub values: Vec<ChangedValue>,
    #[serde(skip)]
    renamed_from: Option<ConfigItemId>,
    #[serde(flatten)]
    pub note: SaveNote,
}

/// What [`Config::save`] wrote, or [`Config::plan`] says it would.
#[derive(Debug, Default)]
pub struct Saved {
    /// Changes that left an item as it was are left out.
    pub config: Vec<Written>,
    /// The settings keys whose value in settings.yaml changed.
    pub settings: Vec<String>,
    /// `settings` with their values before and after.
    pub values: Vec<ChangedValue>,
    /// The Secrets whose value changed.
    pub secrets: Vec<SecretName>,
    /// The Secrets deleted: the save left them unnamed.
    pub secrets_removed: Vec<SecretName>,
}

/// What a checked save has to do.
struct Work {
    writes: Vec<Written>,
    /// Those whose value changes.
    secrets: Vec<(SecretName, Plaintext)>,
    /// To delete.
    unnamed: BTreeSet<SecretName>,
}

/// One file as it is on disk.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Item {
    pub id: ConfigItemId,
    /// Absent when the file is not valid YAML. Keys no field names are left out, and so is
    /// the value of each field in `errors`.
    pub item: Option<Value>,
    /// Non-empty when the running process ignores this file.
    pub errors: Vec<ValidationError>,
}

impl Item {
    /// Why the file does not load, apart from a Secret not set yet: that item is unfinished,
    /// not wrong.
    pub fn refusals(&self) -> impl Iterator<Item = &ValidationError> {
        self.errors.iter().filter(|e| e.message != UNSET_SECRET)
    }
}

/// A config kind and every item in its folder.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct KindItems {
    pub kind: String,
    /// Under the config directory: `indexers`.
    pub folder: String,
    pub items: Vec<Item>,
}

/// The config directory and the kinds claimed from it. Cheap to clone; claim every kind
/// before [`crate::config::register`], which takes a copy.
#[derive(Clone)]
pub struct Config {
    dir: PathBuf,
    store: Store,
    bus: EventBus,
    secrets: Secrets,
    /// In the order claimed: a kind's check may look up kinds claimed before it.
    kinds: Vec<(&'static str, Arc<dyn AnyKind>)>,
    /// By kind: why the store keeps an item from being deleted, if it does.
    in_use: BTreeMap<&'static str, InUse>,
    /// By kind: the store rows an item owns, deleted with it.
    delete_owned: BTreeMap<&'static str, DeleteOwned>,
    /// By kind: writes the store rows that come with an item.
    save_owned: BTreeMap<&'static str, SaveOwned>,
    /// By kind: moves the store rows naming an item to its new id. A kind without one is
    /// never renamed.
    rename: BTreeMap<&'static str, Rename>,
}

type InUse =
    Arc<dyn Fn(&Connection, &ConfigItemId) -> Result<Option<String>, StoreError> + Send + Sync>;

type DeleteOwned =
    Arc<dyn Fn(&Connection, &ConfigItemId, &str) -> Result<(), StoreError> + Send + Sync>;

type SaveOwned =
    Arc<dyn Fn(&Connection, &ConfigItemId, &Value) -> Result<(), StoreError> + Send + Sync>;

/// Takes the old id, then the new one.
type Rename =
    Arc<dyn Fn(&Connection, &ConfigItemId, &ConfigItemId) -> Result<(), StoreError> + Send + Sync>;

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
            kinds: Vec::new(),
            in_use: BTreeMap::new(),
            delete_owned: BTreeMap::new(),
            save_owned: BTreeMap::new(),
            rename: BTreeMap::new(),
        }
    }

    /// Refuses deleting a `K` item while `in_use` says why, such as a Profile Titles have.
    /// [`ConfigKind::refuse_delete`] refuses every item of a kind; this one asks the store,
    /// whose readers (such as bowerbird-wants) this crate cannot depend on.
    pub fn refuse_delete_in_use<K: ConfigKind>(
        &mut self,
        in_use: impl Fn(&Connection, &ConfigItemId) -> Result<Option<String>, StoreError>
        + Send
        + Sync
        + 'static,
    ) {
        self.in_use.insert(K::KEY, Arc::new(in_use));
    }

    /// Deletes the store rows a `K` item owns, such as an Adapter's fixtures, in the
    /// transaction of the save that deletes it. It is told who the save is logged as.
    pub fn delete_with<K: ConfigKind>(
        &mut self,
        delete_owned: impl Fn(&Connection, &ConfigItemId, &str) -> Result<(), StoreError>
        + Send
        + Sync
        + 'static,
    ) {
        self.delete_owned.insert(K::KEY, Arc::new(delete_owned));
    }

    /// Writes the store rows that come with a `K` item, in the transaction of the save that
    /// writes it.
    pub fn save_with<K: ConfigKind>(
        &mut self,
        save_owned: impl Fn(&Connection, &ConfigItemId, &Value) -> Result<(), StoreError>
        + Send
        + Sync
        + 'static,
    ) {
        self.save_owned.insert(K::KEY, Arc::new(save_owned));
    }

    /// Lets a save rename a `K` item: `rename` moves the store rows naming the old id to the
    /// new one, in the transaction of that save.
    pub fn rename_with<K: ConfigKind>(
        &mut self,
        rename: impl Fn(&Connection, &ConfigItemId, &ConfigItemId) -> Result<(), StoreError>
        + Send
        + Sync
        + 'static,
    ) {
        self.rename.insert(K::KEY, Arc::new(rename));
    }

    pub fn secrets(&self) -> &Secrets {
        &self.secrets
    }

    /// Deletes a Secret and logs `secret.removed`, naming `by`.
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
        self.publish(|_| true)
    }

    /// Hands the items of the first kind `touched` picks, and of every kind claimed after it,
    /// to their receivers in the order claimed, as at start. A later kind's check reads the
    /// receivers before it, so a Library left out for the Profile it names loads once that
    /// Profile does.
    fn publish(&self, touched: impl Fn(&str) -> bool) -> Result<(), ConfigError> {
        let first = self.kinds.iter().position(|(key, _)| touched(key));
        for (_, any) in self.kinds.iter().skip(first.unwrap_or(self.kinds.len())) {
            any.publish(&self.read_kind(any.as_ref())?);
        }
        Ok(())
    }

    /// Every item of `any` on disk, settled.
    fn read_kind(&self, any: &dyn AnyKind) -> Result<Vec<(ConfigItemId, File)>, ConfigError> {
        let mut files = read_folder(&self.dir.join(any.folder()))?;
        for (_, file) in &mut files {
            file.settle(any);
        }
        Ok(files)
    }

    /// The id of every `K` item on disk, loaded or not. Blocks on file I/O.
    pub fn ids_on_disk<K: ConfigKind>(&self) -> Result<BTreeSet<K::Id>, ConfigError> {
        let files = item_files(&self.dir.join(K::FOLDER))?;
        let ids = files
            .into_iter()
            .map(|(stem, _)| ConfigItemId::try_new(&stem));
        Ok(ids.filter_map(Result::ok).map(K::Id::from).collect())
    }

    /// Fails on every key in an item on disk that no field of its kind names. Call once
    /// every kind is claimed, at start. Blocks on file I/O.
    pub fn refuse_unknown_keys(&self) -> Result<(), ConfigError> {
        let mut found = Vec::new();
        for (_, any) in &self.kinds {
            for (id, file) in read_folder(&self.dir.join(any.folder()))? {
                let Ok(mut content) = file.content else {
                    continue;
                };
                any.rename_old_keys(&mut content);
                for key in any.drop_unknown(&mut content) {
                    let file = format!("{}/{id}.{EXTENSION}", any.folder());
                    found.push((self.dir.join(file), key));
                }
            }
        }
        if found.is_empty() {
            Ok(())
        } else {
            Err(ConfigError::UnknownKeys(found))
        }
    }

    /// Every set Secret named in any item on disk, valid or not. An unset name is left out:
    /// it is most likely a value, and `config_list` names its field. Blocks on file I/O.
    pub fn item_secrets(&self) -> Result<Vec<ItemSecret>, ConfigError> {
        let mut found = Vec::new();
        for &(kind, ref any) in &self.kinds {
            for (id, file) in read_folder(&self.dir.join(any.folder()))? {
                let Ok(content) = file.content else {
                    continue;
                };
                for (field, name) in any.secret_fields(&content) {
                    if !self.secrets.is_set(&name) {
                        continue;
                    }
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
        self.kind_validated(|_: &K, _: &SaveItems| Vec::new())
    }

    /// [`Self::kind`], with `validate` run after `K::validate` on every item: for checks
    /// that need what core cannot see, such as a Profile's Rules. A save hands it its items of
    /// kinds claimed before `K`, so an item and one it names save in one call.
    pub fn kind_validated<K: ConfigKind>(
        &mut self,
        validate: impl Fn(&K, &SaveItems) -> Vec<ValidationError> + Send + Sync + 'static,
    ) -> Result<KindReceiver<K>, ConfigError> {
        self.kind_checked(validate, |_: &K, _: Option<&K>| Vec::new())
    }

    /// [`Self::kind_validated`], with `on_save` run only by a save, given the item it
    /// replaces: for what the disk says now, which must not keep a saved item from loading.
    pub fn kind_checked<K: ConfigKind>(
        &mut self,
        validate: impl Fn(&K, &SaveItems) -> Vec<ValidationError> + Send + Sync + 'static,
        on_save: impl Fn(&K, Option<&K>) -> Vec<ValidationError> + Send + Sync + 'static,
    ) -> Result<KindReceiver<K>, ConfigError> {
        if self.kinds.iter().any(|(key, _)| *key == K::KEY) {
            return Err(ConfigError::Duplicate(K::KEY));
        }
        let (sender, receiver) = watch::channel(Arc::new(BTreeMap::new()));
        let schema = schema_for::<K>();
        let kind: Arc<dyn AnyKind> = Arc::new(TypedKind::<K> {
            sender,
            validate: Box::new(validate),
            on_save: Box::new(on_save),
            fields: fields_of_kind(&schema),
            schema,
            secrets: self.secrets.clone(),
        });
        kind.publish(&self.read_kind(kind.as_ref())?);
        self.kinds.push((K::KEY, kind));
        Ok(receiver)
    }

    pub fn schemas(&self) -> BTreeMap<&'static str, Value> {
        self.kinds
            .iter()
            .map(|(key, kind)| (*key, kind.schema()))
            .collect()
    }

    /// Each kind by its type's schema name, as it appears in another type's `$defs`.
    pub(crate) fn kinds_by_type(&self) -> BTreeMap<String, &'static str> {
        self.kinds
            .iter()
            .map(|(key, kind)| (kind.type_name(), *key))
            .collect()
    }

    pub fn schema(&self, kind: &str) -> Result<Value, ConfigError> {
        Ok(self.lookup(kind)?.schema())
    }

    /// Every item of `kind`, or of every kind. Blocks on file I/O.
    pub fn list(&self, kind: Option<&str>) -> Result<Vec<KindItems>, ConfigError> {
        let keys: Vec<&str> = match kind {
            Some(kind) => vec![self.lookup(kind).map(|_| kind)?],
            None => self.kinds.iter().map(|(key, _)| *key).collect(),
        };
        let mut kinds = Vec::new();
        for key in keys {
            let any = self.lookup(key)?;
            let files = self.read_kind(any.as_ref())?;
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
        let mut file = read_file(&self.path(any.as_ref(), &id))?.ok_or_else(not_found)?;
        file.settle(any.as_ref());
        Ok(item(any.as_ref(), id, file))
    }

    /// The item as [`Self::list`] answers it; `None` without a file, or with one that is not
    /// valid YAML.
    fn current(&self, any: &dyn AnyKind, id: &ConfigItemId) -> Result<Option<Value>, ConfigError> {
        Ok(read_file(&self.path(any, id))?.and_then(|mut file| {
            file.settle(any);
            item(any, id.clone(), file).item
        }))
    }

    /// `changes` with each one that says what it `was` read as put onto the item as it is now,
    /// and an error for each part changed since. Blocks on file I/O.
    pub(crate) fn onto_current(
        &self,
        mut changes: Vec<Change>,
    ) -> Result<(Vec<Change>, Vec<ItemError>), ConfigError> {
        let mut errors = Vec::new();
        for change in &mut changes {
            let Ok(any) = self.lookup(&change.kind) else {
                continue;
            };
            let Some(was) = change.was.take() else {
                continue;
            };
            let clashes = match (self.current(any.as_ref(), change.read_as())?, &change.item) {
                (None, _) => vec![String::new()],
                (Some(now), None) if now == was => Vec::new(),
                (Some(_), None) => vec![String::new()],
                (Some(now), Some(item)) => match merge(&was, item, &now) {
                    Ok(merged) => {
                        change.item = Some(merged);
                        change.was = Some(now);
                        Vec::new()
                    }
                    Err(clashes) => clashes,
                },
            };
            errors.extend(clashes.into_iter().map(|field| ItemError {
                kind: change.kind.clone(),
                id: change.id.clone(),
                field,
                message: CHANGED_SINCE.to_owned(),
            }));
        }
        Ok((changes, errors))
    }

    /// Whether `changes`, once put onto the items as they are now, save one that
    /// [`ConfigKind::deletes_files`]. Blocks on file I/O.
    pub(crate) fn deletes_files(&self, changes: Vec<Change>) -> Result<bool, ConfigError> {
        let (changes, _) = self.onto_current(changes)?;
        Ok(changes.iter().any(|change| {
            (self.lookup(&change.kind).ok().zip(change.item.as_ref()))
                .is_some_and(|(kind, item)| kind.deletes_files(item))
        }))
    }

    /// Validates `changes` against the files and answers what a save would write, and
    /// every error; writes nothing. A key no field names is an error here, where a load
    /// leaves it out; so is a field newly naming a Secret that is neither set nor among
    /// `setting`, the names the same save sets. Blocks on file I/O.
    pub(crate) fn check(
        &self,
        mut changes: Vec<Change>,
        setting: &BTreeSet<SecretName>,
    ) -> Result<(Vec<Written>, Vec<ItemError>), ConfigError> {
        // A renamed item's old file goes with the same save.
        for at in 0..changes.len() {
            let change = &changes[at];
            let (Some(from), Ok(any)) = (&change.renamed_from, self.lookup(&change.kind)) else {
                continue;
            };
            let (kind, from, to) = (change.kind.clone(), from.clone(), change.id.clone());
            if from != to && read_file(&self.path(any.as_ref(), &from))?.is_some() {
                let old = Change {
                    kind: kind.clone(),
                    id: from.clone(),
                    item: None,
                    was: None,
                    renamed_from: None,
                };
                changes.push(old);
            }
            self.follow_rename(&mut changes, &kind, &from, &to)?;
        }
        // An item is checked after those it may name.
        changes.sort_by_key(|change| {
            let claimed = self.kinds.iter().position(|(key, _)| *key == change.kind);
            claimed.unwrap_or(usize::MAX)
        });
        let mut save_items = SaveItems::default();
        let mut writes = Vec::new();
        let mut errors = Vec::new();
        let mut seen = BTreeSet::new();
        // Nothing mixes with an item this save deletes.
        let deletes: Vec<(String, ConfigItemId)> = changes
            .iter()
            .filter(|change| change.item.is_none())
            .map(|change| (change.kind.clone(), change.id.clone()))
            .collect();
        let deleted: BTreeSet<(&str, &ConfigItemId)> = deletes
            .iter()
            .map(|(kind, id)| (kind.as_str(), id))
            .collect();
        let mut folders: BTreeMap<String, Vec<ConfigItemId>> = BTreeMap::new();
        for mut change in changes {
            let refused_before = errors.len();
            let error = |field: &str, message: String| ItemError {
                kind: change.kind.clone(),
                id: change.id.clone(),
                field: field.to_owned(),
                message,
            };
            let Some((key, any)) = self.kinds.iter().find(|(key, _)| *key == change.kind) else {
                errors.push(error("", self.unknown(&change.kind).to_string()));
                continue;
            };
            if !seen.insert((change.kind.clone(), change.id.clone())) {
                errors.push(error("", "changed twice in one save".to_owned()));
                save_items.insert(key, &change.id, InSave::Refused);
                continue;
            }
            if change.item.is_none()
                && let Some(message) = any.refuse_delete()
            {
                errors.push(error("", message));
                save_items.insert(key, &change.id, InSave::Refused);
                continue;
            }
            // Changed after `onto_current` read it, by a save that came between.
            if let Some(was) = &change.was
                && self.current(any.as_ref(), change.read_as())?.as_ref() != Some(was)
            {
                errors.push(error("", CHANGED_SINCE.to_owned()));
                save_items.insert(key, &change.id, InSave::Refused);
                continue;
            }
            // An unparseable file is still there to replace or delete.
            let before = read_file(&self.path(any.as_ref(), &change.id))?.map(|mut file| {
                file.settle(any.as_ref());
                file.content.unwrap_or(Value::Null)
            });
            if let Some(from) = &change.renamed_from {
                let refused = if !self.rename.contains_key(key) || change.item.is_none() {
                    Some(("renamed_from", "only a saved profile is renamed"))
                } else if before.is_some() {
                    Some(("", "taken"))
                } else if read_file(&self.path(any.as_ref(), from))?.is_none() {
                    Some(("renamed_from", "no such item"))
                } else {
                    None
                };
                if let Some((field, message)) = refused {
                    errors.push(error(field, message.to_owned()));
                    save_items.insert(key, &change.id, InSave::Refused);
                    continue;
                }
            }
            if any.has_secrets() && before.is_none() && change.item.is_some() {
                let on_disk = match folders.entry(change.kind.clone()) {
                    Entry::Occupied(entry) => entry.into_mut(),
                    Entry::Vacant(entry) => {
                        let ids = read_folder(&self.dir.join(any.folder()))?;
                        entry.insert(ids.into_iter().map(|(id, _)| id).collect())
                    }
                };
                let in_save = seen
                    .iter()
                    .filter(|(kind, _)| *kind == change.kind)
                    .map(|(_, id)| id);
                if let Some(other) = on_disk
                    .iter()
                    .chain(in_save)
                    .filter(|other| !deleted.contains(&(change.kind.as_str(), *other)))
                    .find(|other| nests(&change.id, other))
                {
                    errors.push(error("", format!("nests under {} {other}", change.kind)));
                    save_items.insert(key, &change.id, InSave::Refused);
                    continue;
                }
            }
            if let Some(item) = &mut change.item {
                any.take_own_secrets(&change.id, item, setting);
                any.settle(item);
            }
            if let Some(item) = &change.item {
                let named_before = before
                    .as_ref()
                    .map(|before| any.secret_fields(before))
                    .unwrap_or_default();
                let unset: BTreeSet<String> = (any.secret_fields(item).into_iter())
                    .filter(|(field, name)| {
                        !named_before.contains(&(field.clone(), name.clone()))
                            && !setting.contains(name)
                            && !self.secrets.is_set(name)
                    })
                    .map(|(field, _)| field)
                    .collect();
                // An unset name is most likely a value, which any other refusal would echo.
                for invalid in any.check_save(&change.id, item, before.as_ref(), &save_items) {
                    if !unset.contains(&invalid.field) {
                        errors.push(error(&invalid.field, invalid.message));
                    }
                }
                for field in &unset {
                    errors.push(error(field, UNSET_SECRET.to_owned()));
                }
                for unknown in any.drop_unknown(&mut item.clone()) {
                    errors.push(error(
                        &unknown.key,
                        "no such field; config_schema has the kind's fields".to_owned(),
                    ));
                }
            }
            let in_save = match &change.item {
                _ if errors.len() > refused_before => InSave::Refused,
                Some(item) => InSave::Saved(item.clone()),
                None => InSave::Deleted,
            };
            save_items.insert(key, &change.id, in_save);
            let (action, values) = match (&before, &change.item) {
                (None, None) => {
                    errors.push(error("", "no such item to delete".to_owned()));
                    continue;
                }
                (Some(before), Some(item)) if before == item => continue,
                (None, Some(_)) => (ConfigAction::Create, Vec::new()),
                (Some(before), Some(item)) => {
                    // A hand edit can put a Secret's value where its name goes, or under a
                    // key no field names.
                    let mut known = before.clone();
                    let unknown = any.drop_unknown(&mut known);
                    let secrets: Vec<String> = (any.secret_fields(before).into_iter())
                        .chain(any.secret_fields(item))
                        .map(|(field, _)| field)
                        .chain(any.drop_secret_values(&change.id, &mut known))
                        .chain(unknown.into_iter().map(|unknown| unknown.key))
                        .collect();
                    let values = changed_values("", before, item, &secrets);
                    (ConfigAction::Update, values)
                }
                (Some(_), None) => (ConfigAction::Delete, Vec::new()),
            };
            let text = change.item.as_ref().map(render).transpose()?;
            let deleted_name = (before.as_ref())
                .filter(|_| change.item.is_none())
                .and_then(|before| before["name"].as_str())
                .map(str::to_owned);
            writes.push(Written {
                kind: change.kind,
                id: change.id,
                action,
                item: change.item,
                deleted_name,
                text,
                values,
                renamed_from: change.renamed_from,
                note: SaveNote::default(),
            });
        }
        // An item the save leaves alone may name one it changes.
        let after_first_changed = (self.kinds.iter())
            .position(|(key, _)| seen.iter().any(|(kind, _)| kind == key))
            .map_or(self.kinds.len(), |at| at + 1);
        for (key, any) in self.kinds.iter().skip(after_first_changed) {
            for (id, invalid) in any.recheck(&save_items) {
                if !seen.contains(&((*key).to_owned(), id.clone())) {
                    errors.push(ItemError {
                        kind: (*key).to_owned(),
                        id,
                        field: invalid.field,
                        message: invalid.message,
                    });
                }
            }
        }
        Ok((writes, errors))
    }

    /// Every item naming the renamed one names it by its new id, those `changes` leaves alone too.
    fn follow_rename(
        &self,
        changes: &mut Vec<Change>,
        kind: &str,
        from: &ConfigItemId,
        to: &ConfigItemId,
    ) -> Result<(), ConfigError> {
        for (key, any) in &self.kinds {
            let follows = |item: &mut Value| any.follow_rename(item, kind, from, to);
            for change in changes.iter_mut().filter(|change| change.kind == *key) {
                change.item.as_mut().map(follows);
            }
            for (id, file) in read_folder(&self.dir.join(any.folder()))? {
                let changed = changes.iter().any(|c| c.kind == *key && c.id == id);
                let Ok(mut item) = file.content else { continue };
                if !changed && follows(&mut item) {
                    changes.push(Change {
                        kind: (*key).to_owned(),
                        id,
                        item: Some(item),
                        was: None,
                        renamed_from: None,
                    });
                }
            }
        }
        Ok(())
    }

    /// [`Self::check`], and each delete [`Self::refuse_delete_in_use`] refuses. Run where
    /// the save runs, inside the store's call, so nothing starts using an item in between.
    pub(crate) fn check_stored(
        &self,
        connection: &Connection,
        changes: Vec<Change>,
        setting: &BTreeSet<SecretName>,
    ) -> Result<(Vec<Written>, Vec<ItemError>), ConfigError> {
        let deletes: Vec<(String, ConfigItemId)> = (changes.iter())
            .filter(|change| change.item.is_none())
            .map(|change| (change.kind.clone(), change.id.clone()))
            .collect();
        let (writes, mut errors) = self.check(changes, setting)?;
        for (kind, id) in deletes {
            let Some(in_use) = self.in_use.get(kind.as_str()) else {
                continue;
            };
            let refused = |error: &ItemError| error.kind == kind && error.id == id;
            if errors.iter().any(refused) {
                continue;
            }
            if let Some(message) = in_use(connection, &id)? {
                errors.push(ItemError {
                    kind,
                    id,
                    field: String::new(),
                    message,
                });
            }
        }
        Ok((writes, errors))
    }

    /// For each of `ids`, what a save deleting that `K` item alone would refuse, by the save's
    /// own check, for a page to say before anyone asks. An id with no refusal is absent.
    pub async fn delete_refused<K: ConfigKind>(
        &self,
        ids: Vec<K::Id>,
    ) -> Result<BTreeMap<K::Id, Vec<String>>, ConfigError> {
        let mut refused = BTreeMap::new();
        for id in ids {
            let delete = Change {
                kind: K::KEY.to_owned(),
                id: id.clone().into(),
                item: None,
                was: None,
                renamed_from: None,
            };
            let messages = self.refused(delete).await?;
            if !messages.is_empty() {
                refused.insert(id, messages);
            }
        }
        Ok(refused)
    }

    /// What a save replacing `K` item `id` with `item` alone would refuse, by the save's own
    /// check: for a Remove inside one item, such as a Media path in the Library.
    pub async fn replace_refused<K: ConfigKind>(
        &self,
        id: K::Id,
        item: &K,
    ) -> Result<Vec<String>, ConfigError> {
        let replace = Change {
            kind: K::KEY.to_owned(),
            id: id.into(),
            item: Some(
                serde_json::to_value(item).map_err(|e| ConfigError::Serialize(e.to_string()))?,
            ),
            was: None,
            renamed_from: None,
        };
        self.refused(replace).await
    }

    /// Each message once. One at a nested key, in any kind, leads with that key: "A folder outside
    /// Media path films" says what a field takes, not which.
    async fn refused(&self, change: Change) -> Result<Vec<String>, ConfigError> {
        let errors = self.refusals(vec![change], BTreeSet::new()).await?;
        let mut seen = BTreeSet::new();
        Ok((errors.into_iter())
            .map(|error| {
                if error.field.contains('.') {
                    format!("`{}` {}", error.field, error.message)
                } else {
                    error.message
                }
            })
            .filter(|message| seen.insert(message.clone()))
            .collect())
    }

    /// [`Self::check_stored`] on the store's connection: what a save of `changes` refuses.
    pub(crate) async fn refusals(
        &self,
        changes: Vec<Change>,
        setting: BTreeSet<SecretName>,
    ) -> Result<Vec<ItemError>, ConfigError> {
        let config = self.clone();
        let checked = self
            .store
            .call(move |connection| Ok(config.check_stored(connection, changes, &setting)))
            .await?;
        Ok(checked?.1)
    }

    /// Each Secret field `changes` would have sent to another address, by [`moved`].
    /// Blocks on file I/O.
    pub(crate) fn moved_secrets(
        &self,
        changes: &[Change],
        setting: &BTreeSet<SecretName>,
        by: &Caller,
    ) -> Result<Vec<ItemError>, ConfigError> {
        let mut errors = Vec::new();
        for change in changes {
            let (Some(item), Ok(any)) = (&change.item, self.lookup(&change.kind)) else {
                continue;
            };
            if !any.has_secrets() {
                continue;
            }
            let mut item = item.clone();
            any.take_own_secrets(&change.id, &mut item, setting);
            any.settle(&mut item);
            let before = read_file(&self.path(any.as_ref(), &change.id))?
                .and_then(|mut file| {
                    file.settle(any.as_ref());
                    file.content.ok()
                })
                .unwrap_or(Value::Null);
            let fields = moved(
                (&before, &any.secret_fields(&before)),
                (&item, &any.secret_fields(&item)),
                |name| setting.contains(name) || !self.secrets.is_set(name),
                by,
                any.secrets_first(),
            );
            errors.extend(fields.into_iter().map(|field| ItemError {
                kind: change.kind.clone(),
                id: change.id.clone(),
                field,
                message: MOVED.to_owned(),
            }));
        }
        Ok(errors)
    }

    /// Sets `secrets`, then writes `changes`, then the settings `prepared` checked, inside
    /// the store's call so saves run one at a time. Refuses the whole save, writing nothing,
    /// if any change has an error. Changes are checked, answered and logged in claim order,
    /// not the order given. Then deletes the Secrets nothing names any more: of `unnamed`, which
    /// `prepared` stops naming, and of those the changed items named.
    pub async fn save(
        &self,
        changes: Vec<Change>,
        settings: Option<(Arc<SavedSettings>, Prepared)>,
        secrets: BTreeMap<SecretName, Plaintext>,
        unnamed: BTreeSet<SecretName>,
        by: &Caller,
    ) -> Result<Saved, ConfigError> {
        let config = self.clone();
        let by = by.to_string();
        self.store
            .call(move |connection| {
                Ok(config.save_blocking(connection, changes, settings, secrets, unnamed, by))
            })
            .await?
    }

    /// [`Self::save`] by Bowerbird itself, logged as `by`: Config items and Secrets alone. A
    /// person's edit saved since `was` was read is kept, or refuses the save when it is of the
    /// same field.
    pub async fn save_own(
        &self,
        changes: Vec<Change>,
        secrets: BTreeMap<SecretName, Plaintext>,
        by: &str,
    ) -> Result<Saved, ConfigError> {
        let config = self.clone();
        let by = by.to_owned();
        self.store
            .call(move |connection| {
                Ok(config.onto_current(changes).and_then(|(changes, clashes)| {
                    if !clashes.is_empty() {
                        return Err(ConfigError::Invalid(clashes));
                    }
                    config.save_blocking(connection, changes, None, secrets, BTreeSet::new(), by)
                }))
            })
            .await?
    }

    fn save_blocking(
        &self,
        connection: &mut Connection,
        changes: Vec<Change>,
        settings: Option<(Arc<SavedSettings>, Prepared)>,
        secrets: BTreeMap<SecretName, Plaintext>,
        unnamed: BTreeSet<SecretName>,
        by: String,
    ) -> Result<Saved, ConfigError> {
        // Everything checked before anything is written.
        if let Some((settings, prepared)) = &settings {
            settings.can_commit(prepared)?;
        }
        let Work {
            writes,
            secrets,
            unnamed,
        } = self.work(connection, changes, secrets, unnamed)?;
        // Before the Config naming them, so it loads with them.
        let refresh = !secrets.is_empty();
        let mut saved_secrets = Vec::with_capacity(secrets.len());
        for (name, value) in secrets {
            self.secrets.set_blocking(&name, &value)?;
            let event = Event::SecretSaved {
                by: by.clone(),
                secret: name.to_string(),
            };
            let logged = event_log::append(connection, &event)?;
            self.bus.publish(logged);
            saved_secrets.push(name);
        }
        self.write(connection, &writes, by.clone())?;
        if refresh {
            self.refresh()?;
        }
        let (mut keys, mut values) = (Vec::new(), Vec::new());
        if let Some((settings, prepared)) = settings.filter(|(_, p)| !p.changes_nothing()) {
            (keys, values) = settings.commit(prepared)?;
            let transaction = connection.transaction().map_err(StoreError::from)?;
            let event = Event::ConfigUpdated {
                by: by.clone(),
                changes: Vec::new(),
                keys: keys.clone(),
                values: values.clone(),
            };
            let logged = event_log::append(&transaction, &event)?;
            transaction.commit().map_err(StoreError::from)?;
            self.bus.publish(logged);
        }
        // Last, so a failed write above leaves every Secret.
        for name in &unnamed {
            self.secrets.delete_blocking(name)?;
            let event = Event::SecretRemoved {
                by: by.clone(),
                secret: name.to_string(),
            };
            let logged = event_log::append(connection, &event)?;
            self.bus.publish(logged);
        }
        Ok(Saved {
            config: writes,
            settings: keys,
            values,
            secrets: saved_secrets,
            secrets_removed: unnamed.into_iter().collect(),
        })
    }

    /// What [`Self::save`] of the same would write and delete; writes nothing.
    pub(crate) async fn plan(
        &self,
        changes: Vec<Change>,
        settings: Option<Prepared>,
        secrets: BTreeMap<SecretName, Plaintext>,
        unnamed: BTreeSet<SecretName>,
    ) -> Result<Saved, ConfigError> {
        let config = self.clone();
        let work = (self.store)
            .call(move |connection| Ok(config.work(connection, changes, secrets, unnamed)))
            .await??;
        let (settings, values) = settings.map(Prepared::into_changed).unwrap_or_default();
        Ok(Saved {
            config: work.writes,
            settings,
            values,
            secrets: work.secrets.into_iter().map(|(name, _)| name).collect(),
            secrets_removed: work.unnamed.into_iter().collect(),
        })
    }

    /// Checks a save of Config items and Secrets, and answers what it has to do. `unnamed` as
    /// [`Self::save`] takes it. Blocks on file I/O.
    fn work(
        &self,
        connection: &Connection,
        changes: Vec<Change>,
        secrets: BTreeMap<SecretName, Plaintext>,
        mut unnamed: BTreeSet<SecretName>,
    ) -> Result<Work, ConfigError> {
        let setting = secrets.keys().cloned().collect();
        let (writes, errors) = self.check_stored(connection, changes, &setting)?;
        if !errors.is_empty() {
            return Err(ConfigError::Invalid(errors));
        }
        let written = |used: &ItemSecret| {
            (writes.iter()).any(|write| write.kind == used.kind && write.id == used.id)
        };
        if !(writes.is_empty() && unnamed.is_empty()) {
            let (before, kept): (Vec<_>, Vec<_>) =
                self.item_secrets()?.into_iter().partition(written);
            // One outside `<kind>.<id>.` is another's, named by a hand edit.
            let own = before.into_iter().filter(|used| {
                (used.name.as_str()).starts_with(&format!("{}.{}.", used.kind, used.id))
            });
            unnamed.extend(own.map(|used| used.name));
            let mut named: BTreeSet<SecretName> = kept.into_iter().map(|used| used.name).collect();
            for write in &writes {
                if let Some(item) = &write.item {
                    let fields = self.lookup(&write.kind)?.secret_fields(item);
                    named.extend(fields.into_iter().map(|(_, name)| name));
                }
            }
            unnamed.retain(|name| {
                self.secrets.is_set(name) && !setting.contains(name) && !named.contains(name)
            });
        }
        let secrets = (secrets.into_iter())
            .filter(|(name, value)| self.secrets.peek(name).as_ref() != Some(value))
            .collect();
        Ok(Work {
            writes,
            secrets,
            unnamed,
        })
    }

    /// Writes each file atomically and records a `config.updated` Event in the same
    /// transaction, then hands every changed kind's items to its receivers.
    fn write(
        &self,
        connection: &mut Connection,
        writes: &[Written],
        by: String,
    ) -> Result<(), ConfigError> {
        if writes.is_empty() {
            return Ok(());
        }
        let transaction = connection.transaction().map_err(StoreError::from)?;
        let event = Event::ConfigUpdated {
            by: by.clone(),
            changes: writes
                .iter()
                .map(|write| ConfigChange {
                    kind: write.kind.clone(),
                    id: write.id.clone(),
                    action: write.action,
                    item: write.item.clone(),
                    name: write.deleted_name.clone(),
                    changed: Some(write.values.iter().map(|value| value.key.clone()).collect()),
                    values: write.values.clone(),
                })
                .collect(),
            keys: Vec::new(),
            values: Vec::new(),
        };
        let logged = event_log::append(&transaction, &event)?;
        for write in writes.iter().filter(|write| write.item.is_none()) {
            if let Some(delete_owned) = self.delete_owned.get(write.kind.as_str()) {
                delete_owned(&transaction, &write.id, &by)?;
            }
        }
        for write in writes {
            if let (Some(item), Some(save_owned)) =
                (&write.item, self.save_owned.get(write.kind.as_str()))
            {
                save_owned(&transaction, &write.id, item)?;
            }
            if let (Some(from), Some(rename)) =
                (&write.renamed_from, self.rename.get(write.kind.as_str()))
            {
                rename(&transaction, from, &write.id)?;
            }
        }
        let mut touched = BTreeSet::new();
        let written = self
            .write_files(writes, &mut touched)
            .and_then(|()| Ok(transaction.commit().map_err(StoreError::from)?));
        // Even after a failure partway: receivers must match the files already written.
        let published = self.publish(|kind| touched.contains(kind));
        written?;
        self.bus.publish(logged);
        published
    }

    fn write_files<'a>(
        &self,
        writes: &'a [Written],
        touched: &mut BTreeSet<&'a str>,
    ) -> Result<(), ConfigError> {
        for write in writes {
            let any = self.lookup(&write.kind)?;
            let path = self.path(any.as_ref(), &write.id);
            touched.insert(write.kind.as_str());
            match &write.text {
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
        let found = self.kinds.iter().find(|(key, _)| *key == kind);
        found.map(|(_, any)| any).ok_or_else(|| self.unknown(kind))
    }

    fn unknown(&self, kind: &str) -> ConfigError {
        let known: Vec<&str> = self.kinds.iter().map(|(key, _)| *key).collect();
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
    fn type_name(&self) -> String;
    fn schema(&self) -> Value;
    /// [`ConfigKind::settle`], for an item that parses; any other keeps its shape, so an error
    /// names the entry as it was given.
    fn settle(&self, item: &mut Value);

    /// [`ConfigKind::rename_old_keys`].
    fn rename_old_keys(&self, item: &mut Value);
    /// [`ConfigKind::follow_rename`].
    fn follow_rename(
        &self,
        item: &mut Value,
        kind: &str,
        from: &ConfigItemId,
        to: &ConfigItemId,
    ) -> bool;
    fn check(&self, id: &ConfigItemId, item: &Value) -> Vec<ValidationError>;
    /// [`Self::check`], and the kind's save-only check against `before`, the file it replaces.
    fn check_save(
        &self,
        id: &ConfigItemId,
        item: &Value,
        before: Option<&Value>,
        save_items: &SaveItems,
    ) -> Vec<ValidationError>;
    /// [`Self::check`], and each Secret the item names that is not set: what keeps a
    /// file out of the receivers.
    fn check_loaded(&self, id: &ConfigItemId, item: &Value) -> Vec<ValidationError>;
    fn secret_fields(&self, item: &Value) -> BTreeSet<(String, SecretName)>;
    /// Removes from `item` each Secret field holding what is most likely a value rather
    /// than a name: not a Secret's name, or one neither set nor under `<kind>.<id>.`.
    /// Answers their keys.
    fn drop_secret_values(&self, id: &ConfigItemId, item: &mut Value) -> Vec<String>;
    /// Gives each Secret field of `item` left empty its own name under `<kind>.<id>.`,
    /// when that Secret is set or among `setting`.
    fn take_own_secrets(&self, id: &ConfigItemId, item: &mut Value, setting: &BTreeSet<SecretName>);
    /// Some field of the kind names a Secret, so its ids must not nest.
    fn has_secrets(&self) -> bool;
    /// [`ConfigKind::SECRETS_FIRST`].
    fn secrets_first(&self) -> bool;
    /// [`ConfigKind::deletes_files`]. False of an item that does not parse: no save takes it.
    fn deletes_files(&self, item: &Value) -> bool;
    /// Why no item of the kind may be deleted; `None` allows it.
    fn refuse_delete(&self) -> Option<String>;
    /// Removes the keys of `item` no field names, which parsing leaves out, and answers them.
    fn drop_unknown(&self, item: &mut Value) -> Vec<UnknownKey>;
    /// The kind's extra check, run on each item its receiver holds against `save_items`. Only
    /// the extra check: those items already passed `K::validate` at load or save.
    fn recheck(&self, save_items: &SaveItems) -> Vec<(ConfigItemId, ValidationError)>;
    fn publish(&self, files: &[(ConfigItemId, File)]);
}

type Validate<K> = Box<dyn Fn(&K, &SaveItems) -> Vec<ValidationError> + Send + Sync>;
type OnSave<K> = Box<dyn Fn(&K, Option<&K>) -> Vec<ValidationError> + Send + Sync>;

struct TypedKind<K: ConfigKind> {
    sender: watch::Sender<Arc<BTreeMap<K::Id, K>>>,
    validate: Validate<K>,
    on_save: OnSave<K>,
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
    fn parse(
        &self,
        id: &ConfigItemId,
        item: &Value,
        save_items: &SaveItems,
    ) -> Result<K, Vec<ValidationError>> {
        if let Some(message) = K::refuse_id(id) {
            return Err(vec![ValidationError::new("", message)]);
        }
        let named = self.secret_fields(item);
        let outside = foreign_secrets(
            K::KEY,
            id,
            (named.iter()).map(|(field, name)| (field.as_str(), name.as_str())),
        );
        if !outside.is_empty() {
            return Err(outside);
        }
        let refused = item_errors(&self.fields, item);
        if !refused.is_empty() {
            return Err(refused);
        }
        let mut known = item.clone();
        drop_unknown(&self.fields, "", &mut known);
        let parsed: K = serde_path_to_error::deserialize(known.clone()).map_err(|error| {
            let field = match error.path().to_string() {
                root if root == "." => String::new(),
                field => field,
            };
            let message = message_without_value(error, &known);
            vec![ValidationError::new(field, message)]
        })?;
        let mut errors = parsed.validate();
        // The extra check may assume the shape K::validate guarantees.
        if errors.is_empty() {
            errors = (self.validate)(&parsed, save_items);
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

    fn type_name(&self) -> String {
        K::schema_name().into_owned()
    }

    fn schema(&self) -> Value {
        self.schema.clone()
    }

    fn refuse_delete(&self) -> Option<String> {
        K::refuse_delete()
    }

    fn has_secrets(&self) -> bool {
        self.schema
            .get("$defs")
            .and_then(|definitions| definitions.get(SecretName::schema_name().as_ref()))
            .is_some()
    }

    fn secrets_first(&self) -> bool {
        K::SECRETS_FIRST
    }

    fn deletes_files(&self, item: &Value) -> bool {
        serde_json::from_value::<K>(item.clone()).is_ok_and(|parsed| parsed.deletes_files())
    }

    fn rename_old_keys(&self, item: &mut Value) {
        K::rename_old_keys(item);
    }

    fn follow_rename(
        &self,
        item: &mut Value,
        kind: &str,
        from: &ConfigItemId,
        to: &ConfigItemId,
    ) -> bool {
        K::follow_rename(item, kind, from.as_str(), to.as_str())
    }

    fn settle(&self, item: &mut Value) {
        let mut known = item.clone();
        drop_unknown(&self.fields, "", &mut known);
        if serde_json::from_value::<K>(known).is_ok_and(|parsed| parsed.validate().is_empty()) {
            K::settle(item);
        }
    }

    fn check(&self, id: &ConfigItemId, item: &Value) -> Vec<ValidationError> {
        let parsed = self.parse(id, item, &SaveItems::default());
        parsed.err().unwrap_or_default()
    }

    fn check_save(
        &self,
        id: &ConfigItemId,
        item: &Value,
        before: Option<&Value>,
        save_items: &SaveItems,
    ) -> Vec<ValidationError> {
        // Save only: an item already stored under `new` keeps loading (BEHAVIORS 9.33).
        if id.as_str() == "new" {
            return vec![ValidationError::new("", "id `new` is reserved")];
        }
        match self.parse(id, item, save_items) {
            // A file that does not load counts as no item before.
            Ok(parsed) => (self.on_save)(
                &parsed,
                before
                    .and_then(|b| self.parse(id, b, &SaveItems::default()).ok())
                    .as_ref(),
            ),
            Err(errors) => errors,
        }
    }

    fn check_loaded(&self, id: &ConfigItemId, item: &Value) -> Vec<ValidationError> {
        // Before any check that would echo it.
        let values = self.drop_secret_values(id, &mut item.clone());
        if !values.is_empty() {
            let message = format!("not a secret's name under {}.{id}.", K::KEY);
            // With every other value its field refuses: each refused value is hidden.
            let others = (item_errors(&self.fields, item).into_iter())
                .filter(|error| !values.contains(&error.field))
                .collect::<Vec<_>>();
            return (values.iter())
                .map(|field| ValidationError::new(field, message.clone()))
                .chain(others)
                .collect();
        }
        let unset: BTreeSet<String> = self
            .secret_fields(item)
            .into_iter()
            .filter(|(_, name)| !self.secrets.is_set(name))
            .map(|(field, _)| field)
            .collect();
        let mut errors: Vec<ValidationError> = self
            .check(id, item)
            .into_iter()
            .filter(|error| !unset.contains(&error.field))
            .collect();
        errors.extend(
            unset
                .into_iter()
                .map(|field| ValidationError::new(field, UNSET_SECRET)),
        );
        errors
    }

    fn secret_fields(&self, item: &Value) -> BTreeSet<(String, SecretName)> {
        secret_fields(item, &self.schema)
    }

    fn drop_secret_values(&self, id: &ConfigItemId, item: &mut Value) -> Vec<String> {
        let own = format!("{}.{id}.", K::KEY);
        let is_name = |raw: &str| {
            SecretName::try_new(raw)
                .is_ok_and(|name| raw.starts_with(&own) || self.secrets.is_set(&name))
        };
        drop_secret_values(&self.fields, "", item, &is_name)
    }

    fn take_own_secrets(
        &self,
        id: &ConfigItemId,
        item: &mut Value,
        setting: &BTreeSet<SecretName>,
    ) {
        let own = format!("{}.{id}.", K::KEY);
        let is_set = |name: &SecretName| setting.contains(name) || self.secrets.is_set(name);
        take_own_secrets(&self.fields, "", item, &own, &is_set);
    }

    fn drop_unknown(&self, item: &mut Value) -> Vec<UnknownKey> {
        drop_unknown(&self.fields, "", item)
    }

    fn recheck(&self, save_items: &SaveItems) -> Vec<(ConfigItemId, ValidationError)> {
        let items = Arc::clone(&self.sender.borrow());
        let mut errors = Vec::new();
        for (id, item) in items.iter() {
            let id: ConfigItemId = id.clone().into();
            for error in (self.validate)(item, save_items) {
                errors.push((id.clone(), error));
            }
        }
        errors
    }

    fn publish(&self, files: &[(ConfigItemId, File)]) {
        let mut items = BTreeMap::new();
        for (id, file) in files {
            let parsed = match &file.content {
                Ok(content) => match self.check_loaded(id, content) {
                    errors if errors.is_empty() => self.parse(id, content, &SaveItems::default()),
                    errors => Err(errors),
                },
                Err(error) => Err(vec![error.clone()]),
            };
            match parsed {
                Ok(item) => {
                    if let Ok(content) = &file.content {
                        for unknown in self.drop_unknown(&mut content.clone()) {
                            tracing::warn!(
                                file = format!("{}/{id}.{EXTENSION}", K::FOLDER),
                                key = unknown.key,
                                "unknown key; left out"
                            );
                        }
                    }
                    items.insert(K::Id::from(id.clone()), item);
                }
                Err(errors) => {
                    for error in errors {
                        tracing::warn!(
                            file = format!("{}/{id}.{EXTENSION}", K::FOLDER),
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
        Ok(mut content) => {
            let errors = any.check_loaded(&id, &content);
            any.drop_unknown(&mut content);
            for error in &errors {
                hide(&mut content, &error.field);
            }
            Item {
                id,
                item: Some(content),
                errors,
            }
        }
        Err(error) => Item {
            id,
            item: None,
            errors: vec![error],
        },
    }
}

/// Removes the value at dotted `field`, whose keys may hold dots themselves: a refused
/// value may be a Secret's value typed in the wrong place. An array entry becomes null.
fn hide(value: &mut Value, field: &str) -> bool {
    if field.is_empty() {
        return false;
    }
    match value {
        Value::Object(map) => {
            map.remove(field).is_some()
                || map.iter_mut().any(|(key, inner)| {
                    field
                        .strip_prefix(key.as_str())
                        .and_then(|rest| rest.strip_prefix('.'))
                        .is_some_and(|rest| hide(inner, rest))
                })
        }
        Value::Array(items) => {
            // An entry with a valid `id` is named by it, as a Media path is. Ids hold
            // dots, so `tv` prefixes `tv.4k.path`: every entry that could be named is tried.
            let by_id = |entry: &Value| {
                let id = entry.get("id").and_then(Value::as_str)?;
                ConfigItemId::try_new(id).ok()?;
                let rest = field.strip_prefix(id)?;
                match rest.strip_prefix('.') {
                    Some(rest) => Some(rest),
                    None => rest.is_empty().then_some(rest),
                }
            };
            let hide_entry = |entry: &mut Value, rest: &str| {
                if rest.is_empty() {
                    *entry = Value::Null;
                    true
                } else {
                    hide(entry, rest)
                }
            };
            for entry in items.iter_mut() {
                if let Some(rest) = by_id(entry)
                    && hide_entry(entry, rest)
                {
                    return true;
                }
            }
            let (index, rest) = field.split_once('.').unwrap_or((field, ""));
            match (index.parse::<usize>().ok()).and_then(|i| items.get_mut(i)) {
                Some(entry) => hide_entry(entry, rest),
                None => false,
            }
        }
        _ => false,
    }
}

/// Keys come out in one order every time, so a rewrite changes only the lines that
/// changed. A comment in the file is lost.
fn render(item: &Value) -> Result<String, ConfigError> {
    serde_saphyr::to_string(item).map_err(|error| ConfigError::Serialize(error.to_string()))
}

/// Every `<id>.yaml` in `folder` with its path, sorted by id. A missing folder has no items.
/// Dotfiles are skipped: they are a save's temporary files.
fn item_files(folder: &Path) -> Result<Vec<(String, PathBuf)>, ConfigError> {
    let io_error = |source| ConfigError::Io {
        path: folder.to_owned(),
        source,
    };
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(io_error(error)),
    };
    let mut items = Vec::new();
    for entry in entries {
        let path = entry.map_err(io_error)?.path();
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        if let Some(id) = name.strip_suffix(&format!(".{EXTENSION}"))
            && !name.starts_with('.')
        {
            items.push((id.to_owned(), path));
        }
    }
    items.sort();
    Ok(items)
}

/// Every item in `folder`, by id.
fn read_folder(folder: &Path) -> Result<Vec<(ConfigItemId, File)>, ConfigError> {
    let mut files = Vec::new();
    for (stem, path) in item_files(folder)? {
        // No operation can name such a file, so it is not an item; a person renames it.
        let id = match ConfigItemId::try_new(&stem) {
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
    Ok(files)
}

struct File {
    /// The YAML as JSON, or why it does not parse.
    content: Result<Value, ValidationError>,
}

impl File {
    fn settle(&mut self, any: &dyn AnyKind) {
        if let Ok(content) = &mut self.content {
            any.rename_old_keys(content);
            any.settle(content);
        }
    }
}

/// Rewrites the item `id` of kind `K` in `config_dir` when `rewrite` gives it a new shape, before
/// Config loads it: for a key a later build removed, which the kind now refuses. `true` when it
/// wrote. A missing file, or one that does not parse, is left for Config. Blocks on file I/O.
pub fn rewrite_before_load<K: ConfigKind>(
    config_dir: &Path,
    id: &str,
    rewrite: impl FnOnce(&Value) -> Option<Value>,
) -> Result<bool, ConfigError> {
    let path = config_dir.join(K::FOLDER).join(format!("{id}.{EXTENSION}"));
    let Some(File {
        content: Ok(item), ..
    }) = read_file(&path)?
    else {
        return Ok(false);
    };
    let Some(rewritten) = rewrite(&item) else {
        return Ok(false);
    };
    write_atomically(&path, &render(&rewritten)?)?;
    Ok(true)
}

/// [`rewrite_before_load`] over every item of kind `K`. The ids rewritten.
pub fn rewrite_each_before_load<K: ConfigKind>(
    config_dir: &Path,
    rewrite: impl Fn(&Value) -> Option<Value>,
) -> Result<Vec<String>, ConfigError> {
    let mut rewritten = Vec::new();
    for (id, _) in item_files(&config_dir.join(K::FOLDER))? {
        if rewrite_before_load::<K>(config_dir, &id, &rewrite)? {
            rewritten.push(id);
        }
    }
    Ok(rewritten)
}

/// The ids of the `K` items in `config_dir`, before Config loads them. Blocks on file I/O.
pub fn ids_before_load<K: ConfigKind>(config_dir: &Path) -> Result<Vec<String>, ConfigError> {
    let files = item_files(&config_dir.join(K::FOLDER))?;
    Ok(files.into_iter().map(|(id, _)| id).collect())
}

/// Writes a `K` item before Config loads it, over any of its id. Blocks on file I/O.
pub fn write_before_load<K: ConfigKind>(
    config_dir: &Path,
    id: &str,
    item: &Value,
) -> Result<(), ConfigError> {
    let path = config_dir.join(K::FOLDER).join(format!("{id}.{EXTENSION}"));
    write_atomically(&path, &render(item)?)
}

/// Gives the `K` item `from` the id `to`, which none has, before Config loads it; its file is
/// kept as written. Blocks on file I/O.
pub fn rename_before_load<K: ConfigKind>(
    config_dir: &Path,
    from: &str,
    to: &str,
) -> Result<(), ConfigError> {
    let folder = config_dir.join(K::FOLDER);
    let path = |id: &str| folder.join(format!("{id}.{EXTENSION}"));
    confined::rename(&folder, &path(from), &path(to)).map_err(|source| ConfigError::Io {
        path: path(from),
        source,
    })
}

/// Marks a kind whose first items setup saved, so one deleted since is not saved again.
const SET_UP: &str = ".set-up";

/// Whether [`mark_set_up`] ran for `K`. Blocks on file I/O.
pub fn is_set_up<K: ConfigKind>(config_dir: &Path) -> Result<bool, ConfigError> {
    let path = config_dir.join(K::FOLDER).join(SET_UP);
    path.try_exists()
        .map_err(|source| ConfigError::Io { path, source })
}

/// Blocks on file I/O.
pub fn mark_set_up<K: ConfigKind>(config_dir: &Path) -> Result<(), ConfigError> {
    write_atomically(&config_dir.join(K::FOLDER).join(SET_UP), "")
}

/// In a kind's folder: the ids [`place_once`] is done with, one a line.
const PLACED: &str = ".placed";

/// Writes each of `items`, an id and its YAML, into the folder of `K` before Config loads it,
/// the first time a start meets that id. One already there is a person's and stays, and one
/// removed later does not come back. `first` runs before each write, for the store rows that
/// come with it. The ids written. Blocks on file I/O.
pub fn place_once<K: ConfigKind>(
    config_dir: &Path,
    items: &[(&str, &str)],
    first: impl Fn(&str) -> Result<(), StoreError>,
) -> Result<Vec<String>, ConfigError> {
    let folder = config_dir.join(K::FOLDER);
    let list = folder.join(PLACED);
    let mut done: BTreeSet<String> = match fs::read_to_string(&list) {
        Ok(text) => text.lines().map(str::to_owned).collect(),
        Err(error) if error.kind() == io::ErrorKind::NotFound => BTreeSet::new(),
        Err(source) => return Err(ConfigError::Io { path: list, source }),
    };
    let known = done.len();
    let there = ids_before_load::<K>(config_dir)?;
    let mut placed = Vec::new();
    for &(id, text) in items {
        if done.insert(id.to_owned()) && !there.iter().any(|there| there == id) {
            first(id)?;
            write_atomically(&folder.join(format!("{id}.{EXTENSION}")), text)?;
            placed.push(id.to_owned());
        }
    }
    // Last: a start that crashes before this finds what it wrote already there.
    if done.len() > known {
        let mut text = String::new();
        for id in &done {
            text.push_str(id);
            text.push('\n');
        }
        write_atomically(&list, &text)?;
    }
    Ok(placed)
}

/// Moves each item in the folder `from` of `config_dir` into `K::FOLDER`, before Config
/// loads it: for a kind a later build renamed. `rewrite` gives an item its new shape from its
/// id, or `None` to move the file as it is. `from` goes once nothing but dotfiles is left. A crash
/// can leave an item in both folders: when the new file is what this move writes, the old one
/// goes; any other pair stops, naming both. The ids moved. Blocks on file I/O.
pub fn move_before_load<K: ConfigKind>(
    config_dir: &Path,
    from: &str,
    rewrite: impl Fn(&str, &Value) -> Option<Value>,
) -> Result<Vec<String>, ConfigError> {
    let old_folder = config_dir.join(from);
    let new_folder = config_dir.join(K::FOLDER);
    let io_error = |path: &Path| {
        let path = path.to_owned();
        move |source| ConfigError::Io { path, source }
    };
    let mut moved = Vec::new();
    for (id, old) in item_files(&old_folder)? {
        let new = new_folder.join(format!("{id}.{EXTENSION}"));
        let text = fs::read_to_string(&old).map_err(io_error(&old))?;
        let rewritten = match parse(&text).content {
            Ok(item) => rewrite(&id, &item).map(|item| render(&item)),
            Err(_) => None,
        }
        .transpose()?;
        let wanted = rewritten.as_deref().unwrap_or(&text);
        match fs::read_to_string(&new) {
            Ok(there) if there == wanted => {}
            Ok(_) => return Err(ConfigError::Both { old, new }),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                write_atomically(&new, wanted)?;
            }
            Err(source) => return Err(io_error(&new)(source)),
        }
        confined::remove_file(config_dir, &old).map_err(io_error(&old))?;
        moved.push(id);
    }
    let mut left = match fs::read_dir(&old_folder) {
        Ok(left) => left,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(moved),
        Err(source) => return Err(io_error(&old_folder)(source)),
    };
    // Dotfiles left are a crashed save's temporary files; anything else is someone's.
    let kept =
        left.any(|entry| entry.is_ok_and(|e| !e.file_name().to_string_lossy().starts_with('.')));
    if !kept {
        confined::remove_dir_all(config_dir, &old_folder).map_err(io_error(&old_folder))?;
    }
    Ok(moved)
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
    Ok(Some(parse(&text)))
}

fn parse(text: &str) -> File {
    // A snippet would quote the file.
    let options = serde_saphyr::options! { with_snippet: false };
    let content = serde_saphyr::from_str_with_options::<Value>(text, options)
        .map_err(|error| ValidationError::new("", format!("not valid YAML: {error}")));
    File { content }
}

/// Write beside, then rename: a reader sees the old file or the new one, never half.
/// The file is its owner's alone.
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
    let mut file = confined::create_private(&temporary).map_err(io_error)?;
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
                vec![ValidationError::new(
                    "path",
                    "an absolute path, like /media/films",
                )]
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
            was: None,
            renamed_from: None,
        }
    }

    async fn save(config: &Config, changes: Vec<Change>) -> Result<Vec<Written>, ConfigError> {
        let user = Caller::User(bowerbird_core::id::UserId::generate());
        Ok(config
            .save(changes, None, BTreeMap::new(), BTreeSet::new(), &user)
            .await?
            .config)
    }

    fn errors(config: &Config, changes: Vec<Change>) -> Vec<(String, String)> {
        let (_, errors) = config.check(changes, &BTreeSet::new()).unwrap();
        errors
            .into_iter()
            .map(|e| (e.id.to_string(), e.field))
            .collect()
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
    fn a_rewrite_before_load_runs_once() {
        let dir = TempDir::new().unwrap();
        write(&dir, "films", "path: /films\nold: 1\n");
        let rewrite = |item: &Value| {
            let mut item = item.as_object()?.clone();
            item.remove("old")?;
            Some(Value::Object(item))
        };
        let config_dir = dir.path().join("config");
        assert!(rewrite_before_load::<Library>(&config_dir, "films", rewrite).unwrap());
        let written = fs::read(file(&dir, "films")).unwrap();
        assert_eq!(written, b"path: /films\n");
        assert!(!rewrite_before_load::<Library>(&config_dir, "films", rewrite).unwrap());
        assert_eq!(fs::read(file(&dir, "films")).unwrap(), written);
        assert!(!rewrite_before_load::<Library>(&config_dir, "gone", rewrite).unwrap());
        let (_, libraries) = config(&dir);
        assert!(libraries.borrow().contains_key(&LibraryId::new("films")));
    }

    #[test]
    fn ids_on_disk_counts_a_file_that_fails_to_load() {
        let dir = TempDir::new().unwrap();
        write(&dir, "films", "path: /films\n");
        write(&dir, "broken", "path: relative\n");
        let (config, libraries) = config(&dir);
        assert_eq!(libraries.borrow().len(), 1);
        let ids = config.ids_on_disk::<Library>().unwrap();
        let expected = [LibraryId::new("broken"), LibraryId::new("films")];
        assert_eq!(ids, BTreeSet::from(expected));
    }

    #[test]
    fn a_check_names_the_bad_field_and_writes_nothing() {
        let dir = TempDir::new().unwrap();
        let (config, _) = config(&dir);
        let refused = errors(
            &config,
            vec![
                change("films", Some(json!({"path": "relative"}))),
                change("shows", Some(json!({"path": "/s", "typo": 1}))),
                change("gone", None),
                Change {
                    kind: "nope".into(),
                    id: ConfigItemId::try_new("a").unwrap(),
                    item: Some(json!({})),
                    was: None,
                    renamed_from: None,
                },
            ],
        );
        let refused: Vec<(&str, &str)> = refused
            .iter()
            .map(|(id, field)| (id.as_str(), field.as_str()))
            .collect();
        assert_eq!(
            refused,
            [
                ("films", "path"),
                ("shows", "typo"),
                ("gone", ""),
                ("a", "")
            ]
        );
        assert!(!dir.path().join("config").exists(), "check wrote files");
    }

    #[tokio::test]
    async fn a_save_writes_records_and_notifies() {
        let dir = TempDir::new().unwrap();
        let (config, mut libraries) = config(&dir);
        let written = save(
            &config,
            vec![change("films", Some(json!({"path": "/media/films"})))],
        )
        .await
        .unwrap();
        assert_eq!(written[0].action, ConfigAction::Create);
        assert!(libraries.has_changed().unwrap(), "receiver not notified");
        let snapshot = Arc::clone(&libraries.borrow_and_update());
        assert_eq!(
            snapshot[&LibraryId::new("films")].path,
            PathBuf::from("/media/films")
        );
        let got = config.get("library", "films").unwrap();
        assert_eq!(
            fs::read_to_string(file(&dir, "films")).unwrap(),
            "path: /media/films\n"
        );
        assert_eq!(got.item, Some(json!({"path": "/media/films"})));

        let again = save(
            &config,
            vec![change("films", Some(json!({"path": "/media/films"})))],
        )
        .await
        .unwrap();
        assert!(again.is_empty(), "an unchanged item was written");

        let refused = save(&config, vec![change("films", Some(json!({"path": 5})))])
            .await
            .unwrap_err();
        assert!(matches!(refused, ConfigError::Invalid(_)), "{refused}");

        save(&config, vec![change("films", None)]).await.unwrap();
        assert!(libraries.borrow().is_empty(), "delete not published");
        assert!(
            config.list(Some("library")).unwrap()[0].items.is_empty(),
            "file left behind"
        );
    }

    #[tokio::test]
    async fn the_event_names_who_saved() {
        let dir = TempDir::new().unwrap();
        let (config, _) = config(&dir);
        let changes = vec![change("films", Some(json!({"path": "/media/films"})))];
        let user = bowerbird_core::id::UserId::generate();
        config
            .save(
                changes,
                None,
                BTreeMap::new(),
                BTreeSet::new(),
                &Caller::User(user.clone()),
            )
            .await
            .unwrap();
        let events = config
            .store
            .call(|connection| event_log::after(connection, None, 10))
            .await
            .unwrap();
        let Event::ConfigUpdated { by, changes, .. } = &events[0].event else {
            panic!("not config.updated: {:?}", events[0].event);
        };
        assert_eq!(by, user.as_str());
        assert_eq!(changes[0].id.as_str(), "films");
    }

    #[tokio::test]
    async fn an_update_names_the_fields_it_changed() {
        let dir = TempDir::new().unwrap();
        let (config, _) = config(&dir);
        save(
            &config,
            vec![change("films", Some(json!({"path": "/media/films"})))],
        )
        .await
        .unwrap();
        save(
            &config,
            vec![change("films", Some(json!({"path": "/media/movies"})))],
        )
        .await
        .unwrap();
        let events = config
            .store
            .call(|connection| event_log::after(connection, None, 10))
            .await
            .unwrap();
        let changed: Vec<_> = events
            .iter()
            .filter_map(|logged| match &logged.event {
                Event::ConfigUpdated { changes, .. } => Some(changes[0].changed.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(
            changed,
            [Some(Vec::<String>::new()), Some(vec!["path".to_owned()])]
        );
    }

    #[tokio::test]
    async fn an_update_tells_each_value_but_a_secrets_and_deletes_the_one_it_unnames() {
        let dir = TempDir::new().unwrap();
        let (config, _) = config(&dir);
        let user = Caller::User(bowerbird_core::id::UserId::generate());
        let secret = |name: &str| {
            let name = SecretName::try_new(name).unwrap();
            BTreeMap::from([(name, Plaintext::new("hunter2".to_owned()))])
        };
        let item = |path: &str, key: &str| Some(json!({"path": path, "key": key}));
        for (path, key, removed) in [
            ("/media/films", "library.films.a", None),
            ("/media/movies", "library.films.b", Some("library.films.a")),
        ] {
            let saved = config
                .save(
                    vec![change("films", item(path, key))],
                    None,
                    secret(key),
                    BTreeSet::new(),
                    &user,
                )
                .await
                .unwrap();
            let gone = saved.secrets_removed.first().map(SecretName::as_str);
            assert_eq!(gone, removed);
        }
        let events = config
            .store
            .call(|connection| event_log::after(connection, None, 10))
            .await
            .unwrap();
        let values = events
            .iter()
            .filter_map(|logged| match &logged.event {
                Event::ConfigUpdated { changes, .. } => Some(changes[0].values.clone()),
                _ => None,
            })
            .next_back()
            .unwrap();
        let value = |key: &str, from: Value, to: Value, secret| ChangedValue {
            key: key.to_owned(),
            from,
            to,
            secret,
        };
        assert_eq!(
            values,
            [
                value("key", Value::Null, Value::Null, true),
                value("path", json!("/media/films"), json!("/media/movies"), false),
            ]
        );
    }

    /// The save's own check is the last before a write, so it covers the Secrets too.
    #[tokio::test]
    async fn a_refused_save_sets_none_of_its_secrets() {
        let dir = TempDir::new().unwrap();
        let (config, libraries) = config(&dir);
        let name = SecretName::try_new("library.films.key").unwrap();
        let secrets = BTreeMap::from([(name.clone(), Plaintext::new("hunter2".to_owned()))]);
        let user = Caller::User(bowerbird_core::id::UserId::generate());
        let refused = config
            .save(
                vec![change(
                    "films",
                    Some(json!({"path": "relative", "key": name})),
                )],
                None,
                secrets.clone(),
                BTreeSet::new(),
                &user,
            )
            .await;
        assert!(
            matches!(refused, Err(ConfigError::Invalid(_))),
            "{refused:?}"
        );
        assert!(
            !config.secrets().is_set(&name),
            "a refused save set its secret"
        );

        let item = json!({"path": "/f", "key": name});
        config
            .save(
                vec![change("films", Some(item))],
                None,
                secrets,
                BTreeSet::new(),
                &user,
            )
            .await
            .unwrap();
        assert!(config.secrets().is_set(&name));
        assert!(
            libraries.borrow().contains_key(&LibraryId::new("films")),
            "loaded with its secret"
        );
    }

    /// A TMDB v3 key fits a Secret name's pattern: typed into the name field, it would be
    /// saved in plain text and shown back.
    #[test]
    fn a_secret_value_typed_as_its_name_is_refused_unechoed() {
        let dir = TempDir::new().unwrap();
        let (config, _) = config(&dir);
        let typed = "0123456789abcdef0123456789abcdef";
        let item = json!({"path": "/f", "key": typed});
        let (_, refused) = config
            .check(vec![change("films", Some(item))], &BTreeSet::new())
            .unwrap();
        assert_eq!(refused.len(), 1, "{refused:?}");
        assert_eq!(refused[0].field, "key");
        assert!(
            !refused[0].message.contains(typed),
            "{}",
            refused[0].message
        );
        assert!(!file(&dir, "films").exists());

        // Set by the same save, it saves; an unset name the file already holds stays.
        let named = json!({"path": "/f", "key": "library.films.key"});
        let setting = BTreeSet::from([SecretName::try_new("library.films.key").unwrap()]);
        let changes = vec![change("films", Some(named))];
        assert_eq!(config.check(changes, &setting).unwrap().1, []);
        write(&dir, "shows", "path: /s\nkey: library.shows.key\n");
        let moved = json!({"path": "/s2", "key": "library.shows.key"});
        assert_eq!(errors(&config, vec![change("shows", Some(moved))]), []);
    }

    #[tokio::test]
    async fn an_item_naming_an_unset_secret_waits_for_it() {
        let dir = TempDir::new().unwrap();
        write(&dir, "films", "path: /f\nkey: library.films.key\n");
        let (config, libraries) = config(&dir);
        assert!(libraries.borrow().is_empty(), "loaded without its secret");
        let listed = config.get("library", "films").unwrap();
        assert_eq!(listed.errors, [ValidationError::new("key", UNSET_SECRET)]);
        assert!(config.item_secrets().unwrap().is_empty());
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

    /// A file on disk is held to the rule a save is, so no Indexer or Sink ever gets
    /// a Secret not its own.
    #[tokio::test]
    async fn an_item_naming_a_secret_not_its_own_is_left_out_at_load() {
        let dir = TempDir::new().unwrap();
        write(&dir, "films", "path: /f\nkey: auth.session_signing_key\n");
        let (config, libraries) = config(&dir);
        let name = SecretName::try_new("auth.session_signing_key").unwrap();
        config
            .secrets()
            .set(name, Plaintext::new("hunter2".to_owned()))
            .await
            .unwrap();
        config.refresh().unwrap();
        assert!(libraries.borrow().is_empty());
        let listed = config.get("library", "films").unwrap();
        assert_eq!(
            listed.errors,
            [ValidationError::new(
                "key",
                "Secret auth.session_signing_key is not for this item. Its name must start with library.films."
            )]
        );
    }

    #[tokio::test]
    async fn a_failed_write_leaves_the_old_file() {
        let dir = TempDir::new().unwrap();
        let (config, _) = config(&dir);
        write(&dir, "films", "path: /media/films\n");
        // The temporary file's name is taken by a folder, so creating it fails.
        fs::create_dir_all(dir.path().join("config/libraries/.films.yaml.tmp/x")).unwrap();
        let failed = save(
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

    #[test]
    fn multi_line_strings_are_written_as_blocks() {
        let text = render(&json!({"b": "one\ntwo\n", "a": 1})).unwrap();
        assert_eq!(text, "a: 1\nb: |\n  one\n  two\n");
    }

    #[test]
    fn kind_validated_refuses_at_check_and_skips_on_load() {
        let dir = TempDir::new().unwrap();
        write(&dir, "ok", "path: /ok\n");
        write(&dir, "pool", "path: /pool\n");
        let mut config = new_config(&dir);
        let libraries = config
            .kind_validated(|library: &Library, _: &SaveItems| {
                if library.path.starts_with("/pool") {
                    vec![ValidationError::new("path", "no pool")]
                } else {
                    Vec::new()
                }
            })
            .unwrap();
        let loaded: Vec<String> = libraries.borrow().keys().map(ToString::to_string).collect();
        assert_eq!(loaded, vec!["ok"]);
        let refused = errors(
            &config,
            vec![change("more", Some(json!({"path": "/pool/more"})))],
        );
        assert_eq!(refused, [("more".to_owned(), "path".to_owned())]);
    }

    /// A kind claimed after [`Library`] that names one, as the real Library names a Profile.
    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
    struct Shelf {
        library: String,
    }

    impl ConfigKind for Shelf {
        const KEY: &'static str = "shelf";
        const FOLDER: &'static str = "shelves";
        type Id = bowerbird_core::id::ProfileId;
    }

    /// An item left out for the item it names, which did not load then, loads
    /// once a save makes that item load, with no restart.
    #[tokio::test]
    async fn an_item_left_out_for_another_loads_once_that_one_does() {
        let dir = TempDir::new().unwrap();
        write(&dir, "films", "path: relative\n");
        let shelf = dir.path().join("config/shelves/main.yaml");
        fs::create_dir_all(shelf.parent().unwrap()).unwrap();
        fs::write(&shelf, "library: films\n").unwrap();
        let (mut config, libraries) = config(&dir);
        let named = libraries.clone();
        let shelves = config
            .kind_validated(move |shelf: &Shelf, _: &SaveItems| {
                let id = LibraryId::new(&shelf.library);
                if named.borrow().contains_key(&id) {
                    Vec::new()
                } else {
                    vec![ValidationError::new("library", "a library that loads")]
                }
            })
            .unwrap();
        assert!(shelves.borrow().is_empty());
        save(
            &config,
            vec![change("films", Some(json!({"path": "/films"})))],
        )
        .await
        .unwrap();
        assert!(libraries.borrow().contains_key(&LibraryId::new("films")));
        let loaded: Vec<String> = shelves.borrow().keys().map(ToString::to_string).collect();
        assert_eq!(loaded, ["main"]);
    }

    /// Invariant 1: one Library, under the id Bowerbird reads.
    #[test]
    fn a_library_under_another_id_is_refused_at_check_and_load() {
        let dir = TempDir::new().unwrap();
        let library = "media_paths: [{id: films, path: /films}]\n";
        for id in ["library", "films"] {
            let path = dir.path().join(format!("config/library/{id}.yaml"));
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, library).unwrap();
        }
        let mut config = new_config(&dir);
        let libraries = config.kind::<bowerbird_core::Library>().unwrap();
        let loaded: Vec<String> = libraries.borrow().keys().map(ToString::to_string).collect();
        assert_eq!(loaded, ["library"]);
        let item = json!({"media_paths": [{"id": "films", "path": "/films"}]});
        let changes = |id: &str| {
            vec![Change {
                kind: "library".into(),
                id: ConfigItemId::try_new(id).unwrap(),
                item: Some(item.clone()),
                was: None,
                renamed_from: None,
            }]
        };
        let (_, refused) = config.check(changes("films"), &BTreeSet::new()).unwrap();
        assert_eq!(
            refused
                .iter()
                .map(|e| e.message.as_str())
                .collect::<Vec<_>>(),
            ["there is one library and its id is `library`; write this item as `library`"]
        );
        assert_eq!(
            config
                .check(changes("library"), &BTreeSet::new())
                .unwrap()
                .1,
            []
        );
    }

    /// Deleting the Library would drop every Media path past the rule that keeps one.
    #[tokio::test]
    async fn the_library_is_never_deleted() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config/library/library.yaml");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "media_paths: [{id: films, path: /films}]\n").unwrap();
        let mut config = new_config(&dir);
        let libraries = config.kind::<bowerbird_core::Library>().unwrap();
        let delete = vec![Change {
            kind: "library".into(),
            id: ConfigItemId::try_new("library").unwrap(),
            item: None,
            was: None,
            renamed_from: None,
        }];
        let Err(ConfigError::Invalid(refused)) = save(&config, delete).await else {
            panic!("a delete of the library was not refused");
        };
        assert_eq!(
            refused
                .iter()
                .map(|e| e.message.as_str())
                .collect::<Vec<_>>(),
            ["the library is never deleted; remove a media path from `media_paths`"]
        );
        assert!(path.exists());
        assert_eq!(libraries.borrow().len(), 1);
    }

    #[test]
    fn a_media_path_saved_with_its_filesystem_loads_and_its_file_is_left_as_it_is() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config/library/library.yaml");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let saved = "media_paths: [{id: films, path: /films, storage: {filesystem: zfs}}]\n";
        fs::write(&path, saved).unwrap();
        let mut config = new_config(&dir);
        let libraries = config.kind::<bowerbird_core::Library>().unwrap();
        config.refuse_unknown_keys().unwrap();
        assert_eq!(libraries.borrow().len(), 1);
        assert_eq!(fs::read_to_string(&path).unwrap(), saved);
    }

    #[test]
    fn an_unknown_key_in_an_item_refuses_naming_file_key_and_the_closest() {
        let dir = TempDir::new().unwrap();
        write(&dir, "films", "path: /films\n");
        let (config, _) = config(&dir);
        config.refuse_unknown_keys().unwrap();
        write(&dir, "films", "path: /films\npaht: /f\nzzzzzz: 1\n");
        let refused = config.refuse_unknown_keys().unwrap_err().to_string();
        let film = file(&dir, "films");
        let film = film.display();
        assert_eq!(
            refused,
            format!(
                "file {film}: unknown key `paht`, did you mean `path`?; \
                 file {film}: unknown key `zzzzzz`"
            )
        );
    }

    /// One edited in while Bowerbird runs keeps the item loaded; the next save drops it.
    #[tokio::test]
    async fn an_unknown_key_edited_in_while_running_is_left_out_and_a_save_drops_it() {
        let dir = TempDir::new().unwrap();
        write(&dir, "films", "path: /films\nold_name: 1\n");
        write(&dir, "shows", "path: [1]\nold_name: 1\n");
        let (config, libraries) = config(&dir);
        let loaded: Vec<String> = libraries.borrow().keys().map(ToString::to_string).collect();
        assert_eq!(loaded, ["films"]);
        let films = config.get("library", "films").unwrap();
        assert_eq!(films.errors, []);
        assert_eq!(films.item, Some(json!({"path": "/films"})));
        let shows = config.get("library", "shows").unwrap();
        assert_eq!(shows.errors[0].field, "path", "{:?}", shows.errors);

        save(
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
        assert_eq!(items[0].item, None);
        assert!(
            !items[0].errors.is_empty(),
            "bad YAML listed without errors"
        );
        assert!(items[1].errors.is_empty(), "{:?}", items[1].errors);
    }

    /// A refused Media path names the example its empty field shows.
    #[test]
    fn a_refused_media_path_names_the_example_its_field_shows() {
        let fields = fields_of_kind(&schema_for::<bowerbird_core::Library>());
        let media_paths = fields.iter().find(|f| f.key == "media_paths").unwrap();
        let item = media_paths.item.as_ref().unwrap();
        let path = item.fields.iter().find(|f| f.key == "path").unwrap();
        let example = path.example.as_deref().unwrap();

        let library: bowerbird_core::Library =
            serde_json::from_value(json!({"media_paths": [{"id": "films", "path": "films"}]}))
                .unwrap();
        let errors = library.validate();
        let refusal = errors
            .iter()
            .find(|error| error.field == "media_paths.films.path")
            .unwrap();
        assert_eq!(refusal.message, format!("an absolute path, like {example}"));
    }

    #[test]
    fn a_written_file_is_its_owners_alone() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.yaml");
        write_atomically(&path, "a: 1").unwrap();
        let mode = fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}
