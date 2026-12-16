//! The contract a Config kind meets. The machinery (files, checks, the save) lives in
//! `bowerbird-config`; a kind lives with the crate that uses it and depends only on core.

use std::collections::BTreeMap;
use std::fmt::Display;
use std::sync::Arc;

use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tokio::sync::watch;

use crate::id::ConfigItemId;
use crate::text_enum;

/// A kind's valid items by id, replaced on every save that touches the kind.
pub type KindReceiver<K> = watch::Receiver<Arc<BTreeMap<<K as ConfigKind>::Id, K>>>;

/// One kind of Config item, stored one item per file in its own folder.
///
/// Derive `Deserialize` with `#[serde(deny_unknown_fields)]`: its schema then names every
/// key, so one it does not is reported as Unknown rather than read. Hold
/// secrets as references, never values: items are written back to disk and into Events.
pub trait ConfigKind: Serialize + DeserializeOwned + JsonSchema + Send + Sync + 'static {
    /// snake_case, singular: `profile`.
    const KEY: &'static str;
    /// The folder under the config directory: `profiles`.
    const FOLDER: &'static str;
    /// The item's id is its file name without `.yaml`.
    type Id: From<ConfigItemId> + Into<ConfigItemId> + Display + Clone + Ord + Send + Sync + 'static;

    /// Checks the schema cannot express. `field` is a dotted path inside the item.
    fn validate(&self) -> Vec<ValidationError> {
        Vec::new()
    }

    /// Why no item of this kind may have this id: for a kind of which there is exactly one.
    fn refuse_id(_id: &ConfigItemId) -> Option<String> {
        None
    }

    /// Why no item of this kind may be deleted; `None` allows it.
    fn refuse_delete() -> Option<String> {
        None
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ValidationError {
    /// Dotted path inside the item; empty for the item as a whole.
    pub field: String,
    pub message: String,
}

impl ValidationError {
    pub fn new(field: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            field: field.into(),
            message: message.into(),
        }
    }
}

/// The items of the save being checked: what a kind's check sees of an item it names before
/// the save writes it. A check reads only kinds claimed before its own; empty at load.
#[derive(Default)]
pub struct SaveItems(BTreeMap<(&'static str, ConfigItemId), InSave<serde_json::Value>>);

/// What a save holds for one item.
pub enum InSave<K> {
    Saved(K),
    Deleted,
    /// Its own errors say why.
    Refused,
}

impl SaveItems {
    pub fn insert(
        &mut self,
        kind: &'static str,
        id: &ConfigItemId,
        item: InSave<serde_json::Value>,
    ) {
        self.0.insert((kind, id.clone()), item);
    }

    /// `None`: the save leaves `id` alone.
    pub fn get<K: ConfigKind>(&self, id: &K::Id) -> Option<InSave<K>> {
        Some(match self.0.get(&(K::KEY, id.clone().into()))? {
            InSave::Saved(item) => match serde_json::from_value(item.clone()) {
                Ok(item) => InSave::Saved(item),
                // Not reached: the save checked that `item` parses as K before inserting it.
                Err(_) => InSave::Refused,
            },
            InSave::Deleted => InSave::Deleted,
            InSave::Refused => InSave::Refused,
        })
    }
}

/// A Config item names only Secrets under `<kind>.<id>.`, the names a page gives its fields:
/// any caller may point an item at an address of its choosing, so naming another's Secret,
/// or Bowerbird's own, would send it there (#854). `named` is (field, Secret name).
pub fn foreign_secrets<'a, F: Into<String>>(
    kind: &str,
    id: &ConfigItemId,
    named: impl IntoIterator<Item = (F, &'a str)>,
) -> Vec<ValidationError> {
    let own = format!("{kind}.{id}.");
    named
        .into_iter()
        .filter(|(_, name)| !name.starts_with(&own))
        .map(|(field, name)| {
            ValidationError::new(
                field,
                format!("Secret {name} is not this item's: name one under {own}"),
            )
        })
        .collect()
}

/// Ids where one is the other's prefix up to a `.` share Secret names: `tracker.one.access.`
/// is `one`'s and `one.access`'s alike.
pub fn nests(a: &ConfigItemId, b: &ConfigItemId) -> bool {
    let under = |a: &str, b: &str| a.strip_prefix(b).is_some_and(|rest| rest.starts_with('.'));
    under(a.as_str(), b.as_str()) || under(b.as_str(), a.as_str())
}

/// A list entry's field: by its `id`, as a Media path is, so a refusal names it however the
/// list is ordered; by its place when it has none or `id` is not a valid one, since what was
/// typed may be a secret (invariant 6).
pub fn entry_field(list: &str, index: usize, id: Option<&str>) -> String {
    match id {
        Some(id) if ConfigItemId::try_new(id).is_ok() => format!("{list}.{id}"),
        _ => format!("{list}.{index}"),
    }
}

text_enum! {
    pub enum ConfigAction ("config action") {
        Create = "create",
        /// Also a first save over a built-in item of the same id.
        Update = "update",
        Delete = "delete",
        /// A delete of an item that replaced a built-in one: the built-in is back.
        Reset = "reset",
    }
}

/// One item changed by a save, with its new content (`None` once deleted).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ConfigChange {
    pub kind: String,
    pub id: ConfigItemId,
    pub action: ConfigAction,
    pub item: Option<serde_json::Value>,
}
