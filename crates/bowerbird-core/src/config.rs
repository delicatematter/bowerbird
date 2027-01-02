//! The contract a Config kind meets. The machinery (files, checks, the save) lives in
//! `bowerbird_config::config`; a kind lives with the crate that uses it and depends only on core.

use std::collections::BTreeMap;
use std::fmt::Display;
use std::sync::Arc;

use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tokio::sync::watch;

use crate::id::{ConfigItemId, MediaPathId};
use crate::text_enum;

/// A kind's valid items by id, replaced on every save that touches the kind.
pub type KindReceiver<K> = watch::Receiver<Arc<BTreeMap<<K as ConfigKind>::Id, K>>>;

/// What `settings_save` would refuse removing each of these Settings items for; one it takes
/// is absent. The Config area answers by the save's own check.
pub type RemoveRefusedOf<Id> = Arc<
    dyn Fn(
            Vec<Id>,
        ) -> futures::future::BoxFuture<
            'static,
            Result<BTreeMap<Id, Vec<String>>, crate::OperationError>,
        > + Send
        + Sync,
>;

/// One kind of Config item, its items in one file by id.
///
/// Derive `Deserialize` with `#[serde(deny_unknown_fields)]`: its schema then names every
/// key, so one it does not is reported as Unknown rather than read. Hold
/// secrets as references, never values: items are written back to disk and into Events.
pub trait ConfigKind: Serialize + DeserializeOwned + JsonSchema + Send + Sync + 'static {
    /// snake_case, singular: `profile`.
    const KEY: &'static str;
    /// The file under the config folder without `.yaml`, and the key its items are under:
    /// `profiles`.
    const FILE: &'static str;
    /// The id of the one item there is, which its file then holds under that id.
    const ONLY_ID: Option<&'static str> = None;
    type Id: From<ConfigItemId> + Into<ConfigItemId> + Display + Clone + Ord + Send + Sync + 'static;

    /// An agent may save a new item whose Secrets are stored already, as `docs/adapters.md` has
    /// it do. Of any other kind, a Token's new item gives its Secrets in the same save.
    const SECRETS_FIRST: bool = false;

    /// Whether it leads to Library files being deleted: a Token then needs `delete` to save it.
    fn deletes_files(&self) -> bool {
        false
    }

    /// Checks the schema cannot express. `field` is a dotted path inside the item.
    fn validate(&self) -> Vec<ValidationError> {
        Vec::new()
    }

    /// Puts an item that parses into the one shape this kind keeps, on every load and save, so
    /// no reader meets another. The file on disk keeps its own until the next save.
    fn settle(_item: &mut serde_json::Value) {}

    /// Names item `to` of `kind` where `item` named `from`, which the same save renames; whether it
    /// did.
    fn follow_rename(_item: &mut serde_json::Value, _kind: &str, _from: &str, _to: &str) -> bool {
        false
    }

    /// Why no item of this kind may have this id, such as a second Library.
    fn refuse_id(_id: &ConfigItemId) -> Option<String> {
        None
    }

    /// Why no item of this kind may be deleted; `None` allows it. A refusal that reads the
    /// store is `Config::refuse_delete_in_use`, registered where the store's readers live.
    fn refuse_delete() -> Option<String> {
        None
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ValidationError {
    /// Dotted path inside the item; empty for the item as a whole.
    pub field: String,
    /// What the field takes, with its bound, as its form says it: "an absolute path, like
    /// /media/films", "at least one media path". Never "must": a page shows it beside the
    /// form's own refusals.
    #[schemars(with = "crate::FreeText")]
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cause: Option<FieldCause>,
}

/// A refusal a page acts on; its `message` holds the words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum FieldCause {
    /// The secret it names is not set: the item is unfinished, not wrong.
    UnsetSecret,
    /// No such key.
    UnknownKey,
    /// The saved secret it names is not sent to what was typed.
    SecretNotSent,
    /// The folder overlaps another media path.
    Overlaps { media_path_id: MediaPathId },
}

impl ValidationError {
    pub fn new(field: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            field: field.into(),
            message: message.into(),
            cause: None,
        }
    }

    pub fn because(mut self, cause: FieldCause) -> Self {
        self.cause = Some(cause);
        self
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
/// or Bowerbird's own, would send it there. `named` is (field, Secret name).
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
                format!("Secret {name} is not for this item. Its name must start with {own}"),
            )
        })
        .collect()
}

/// Ids where one is the other's prefix up to a `.` share Secret names: `tracker.alpha.access.`
/// is `alpha`'s and `alpha.access`'s alike.
pub fn nests(a: &ConfigItemId, b: &ConfigItemId) -> bool {
    under(a.as_str(), b.as_str()) || under(b.as_str(), a.as_str())
}

/// `inner` sits inside `outer` as a dotted key: `access.api_key` under `access`, not `accessor`.
fn under(inner: &str, outer: &str) -> bool {
    (inner.strip_prefix(outer)).is_some_and(|rest| rest.starts_with('.'))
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
        Update = "update",
        Delete = "delete",
    }
}

/// What a start of a newer Bowerbird brought to one config file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ConfigUpdate {
    /// `profiles.yaml`.
    pub file: String,
    /// The file's version before.
    pub from: u32,
    /// And after.
    pub to: u32,
    /// One line for each version in between.
    pub notes: Vec<String>,
    /// The fields it left as the person has them, each with its `update_conflict`.
    pub held_back: Vec<HeldBack>,
}

/// A field an update left as the person has it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct HeldBack {
    #[serde(flatten)]
    pub item: crate::WarningItem,
    pub warning_id: crate::id::WarningId,
}

/// One item changed by a save, with its new content (`None` once deleted).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ConfigChange {
    pub kind: String,
    pub id: ConfigItemId,
    pub action: ConfigAction,
    pub item: Option<serde_json::Value>,
    /// What a deleted item was called, where its kind has a `name`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// `Some` lists an update's changed fields, dotted (`access.api_key`); empty for a create or
    /// delete.
    pub changed: Option<Vec<String>>,
    /// `changed` with each field's value before and after.
    pub values: Vec<ChangedValue>,
}

/// A field a save changed, with its value before and after; null where it was or is unset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ChangedValue {
    /// Dotted, whole: `media_paths`, `engine.languages`.
    pub key: String,
    pub from: serde_json::Value,
    pub to: serde_json::Value,
    /// A secret field: `from` and `to` are null, and only the change is told.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub secret: bool,
}

impl ChangedValue {
    /// A key that is one of `secrets` (Secret fields' dotted keys), sits inside one, or holds
    /// one (a group set whole) tells no value.
    pub fn new(
        key: String,
        from: &serde_json::Value,
        to: &serde_json::Value,
        secrets: &[String],
    ) -> Self {
        let secret = (secrets.iter())
            .any(|secret| *secret == key || under(&key, secret) || under(secret, &key));
        let shown = |value: &serde_json::Value| {
            if secret {
                serde_json::Value::Null
            } else {
                value.clone()
            }
        };
        Self {
            from: shown(from),
            to: shown(to),
            key,
            secret,
        }
    }
}

/// The dotted fields that differ between two versions of a Config item or of the settings; a
/// missing field reads as null. A list is one field: a Level added to a Profile reads `levels`.
pub fn changed_fields(before: &serde_json::Value, after: &serde_json::Value) -> Vec<String> {
    changed_values("", before, after, &[])
        .into_iter()
        .map(|changed| changed.key)
        .collect()
}

/// [`changed_fields`] with their values, keyed under `at`; see [`ChangedValue::new`].
pub fn changed_values(
    at: &str,
    before: &serde_json::Value,
    after: &serde_json::Value,
    secrets: &[String],
) -> Vec<ChangedValue> {
    let mut changed = Vec::new();
    differ(at, before, after, &mut |key, from, to| {
        changed.push(ChangedValue::new(key, from, to, secrets));
    });
    changed
}

fn differ(
    at: &str,
    before: &serde_json::Value,
    after: &serde_json::Value,
    changed: &mut impl FnMut(String, &serde_json::Value, &serde_json::Value),
) {
    let (serde_json::Value::Object(before), serde_json::Value::Object(after)) = (before, after)
    else {
        if before != after && !at.is_empty() {
            changed(at.to_owned(), before, after);
        }
        return;
    };
    let keys: std::collections::BTreeSet<&String> = before.keys().chain(after.keys()).collect();
    let null = serde_json::Value::Null;
    for key in keys {
        let field = if at.is_empty() {
            key.clone()
        } else {
            format!("{at}.{key}")
        };
        let (old, new) = (before.get(key), after.get(key));
        differ(&field, old.unwrap_or(&null), new.unwrap_or(&null), changed);
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{ChangedValue, changed_fields, changed_values};

    #[test]
    fn changed_values_tell_each_value_and_hide_a_secret_fields() {
        let before = json!({"access": {"api_key": "a.key", "user": "u"}, "follow": false});
        let after = json!({
            "access": {"api_key": "b.key", "user": "v"},
            "follow": true,
            "login": {"password": "c.key"},
        });
        let secrets = ["access.api_key".to_owned(), "login.password".to_owned()];
        let changed = changed_values("", &before, &after, &secrets);
        let value = |key: &str, from, to, secret| ChangedValue {
            key: key.to_owned(),
            from,
            to,
            secret,
        };
        assert_eq!(
            changed,
            [
                value("access.api_key", json!(null), json!(null), true),
                value("access.user", json!("u"), json!("v"), false),
                value("follow", json!(false), json!(true), false),
                value("login", json!(null), json!(null), true),
            ]
        );
    }

    #[test]
    fn changed_fields_name_each_dotted_field_that_differs() {
        let before = json!({
            "name": "hd",
            "access": {"api_key": "tracker.a.access.api_key", "user": "u"},
            "levels": [1, 2],
            "gone": true,
        });
        let after = json!({
            "name": "hd",
            "access": {"api_key": "tracker.a.access.key", "user": "u"},
            "levels": [1, 2],
            "new": 3,
        });
        assert_eq!(
            changed_fields(&before, &after),
            ["access.api_key", "gone", "new"]
        );
    }
}
