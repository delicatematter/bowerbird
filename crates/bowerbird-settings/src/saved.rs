use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use bowerbird_core::config::{ChangedValue, changed_fields, changed_values};
use bowerbird_core::{ValidationError, confined, disk};
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::{Map, Value};
use tokio::sync::watch;
use tokio::time::Instant;

use crate::config::merge::{CHANGED_SINCE, merge};
use crate::field::{Field, Shape, fields_of};
use crate::settings::{Effective, Origin, SETTINGS_FILE, SettingsError};

/// The refusal of a key no setting has.
pub const NO_SUCH_SETTING: &str = "no such setting";

/// How long `serve` waits between a save that needs a restart and the restart, so every
/// open page can count it down.
pub const RESTART_HOLD: Duration = Duration::from_secs(3);

/// Whole seconds until `at`, rounded up: what a countdown shows.
pub fn seconds_until(at: Instant) -> u32 {
    let left = at.saturating_duration_since(Instant::now());
    u32::try_from(left.as_millis().div_ceil(1000)).unwrap_or(u32::MAX)
}

/// The settings this process runs with, and those the file holds since its last save: what
/// the next start reads.
pub struct SavedSettings {
    running: Effective,
    next: Mutex<Effective>,
    /// Every section as published last, before paths resolve: the start's, then each save
    /// that applied at once. Pinned after `next`.
    in_force: Mutex<Map<String, Value>>,
    /// When `serve` restarts: set by the first save that changed a key only a restart
    /// applies.
    restart: watch::Sender<Option<Instant>>,
}

#[derive(Debug, thiserror::Error)]
pub enum SaveError {
    #[error("another save changed the settings since this one was checked")]
    Conflict,
    #[error(transparent)]
    File(#[from] SettingsError),
    #[error("{}: {source}", path.display())]
    Io { path: PathBuf, source: io::Error },
    #[error("cannot write the settings as YAML: {0}")]
    Serialize(String),
    #[error("an earlier save panicked")]
    Poisoned,
    #[error("{} sets both {old} and {new}: keep {new}", path.display())]
    BothSections {
        path: PathBuf,
        old: String,
        new: String,
    },
}

/// A save checked against every section and ready to write.
pub struct Prepared {
    /// The file's content the save was checked over: the last save's.
    base: Map<String, Value>,
    next: Effective,
    /// Only those whose value in the file changes.
    keys: Vec<String>,
    /// `keys` with their values before and after, as the `config.updated` Event tells them.
    changed: Vec<ChangedValue>,
}

impl Prepared {
    /// Then nothing is written, logged or restarted.
    pub fn changes_nothing(&self) -> bool {
        self.keys.is_empty()
    }

    /// The keys whose value in the file changes, and their values before and after.
    pub(crate) fn into_changed(self) -> (Vec<String>, Vec<ChangedValue>) {
        (self.keys, self.changed)
    }
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct SettingsView {
    /// One `group` per section: each key's shape, default, choices or range, description,
    /// `pinned` with why when no save may change it, and `restarts` with why when a save
    /// that changes it restarts `serve`.
    pub fields: Vec<Field>,
    /// Every section as the next start reads it, before paths resolve.
    pub values: Map<String, Value>,
    /// Where each value that is not a default came from, by dotted key: `file
    /// <path>` (settings.yaml, which settings_save writes) or `environment <NAME>` (pinned).
    pub origins: BTreeMap<String, String>,
    /// A save changed a key whose field has `restarts`, and `serve` is restarting to apply
    /// it.
    pub restarting: bool,
}

const HEADER: &str = "# Bowerbird rewrites this file on every settings save and keeps no comments.\n# BOWERBIRD_<SECTION>__<KEY> environment variables win over it.\n";

impl SavedSettings {
    pub fn new(running: Effective) -> Self {
        Self {
            next: Mutex::new(running.clone()),
            in_force: Mutex::new(running.configured.clone()),
            running,
            restart: watch::Sender::new(None),
        }
    }

    /// Turns to the moment of the restart, [`RESTART_HOLD`] after a save that changed a key
    /// on a section's `RESTART` or `PINNED` list. `serve` holds one and restarts on it;
    /// without a holder nothing restarts and the next start applies it.
    pub fn restart(&self) -> watch::Receiver<Option<Instant>> {
        self.restart.subscribe()
    }

    /// Whether a save is waiting on a restart that a `serve` in this process is making.
    pub fn restarting(&self) -> bool {
        self.restart.borrow().is_some() && self.restart.receiver_count() > 0
    }

    /// Seconds until that restart, while [`Self::restarting`].
    pub fn restart_in(&self) -> Option<u32> {
        let at = (*self.restart.borrow())?;
        self.restarting().then(|| seconds_until(at))
    }

    pub fn running(&self) -> &Effective {
        &self.running
    }

    /// The settings as the last save left them: what the next start reads.
    pub fn next(&self) -> Result<Effective, SaveError> {
        let next = self.next.lock().map_err(|_| SaveError::Poisoned)?;
        Ok(next.clone())
    }

    pub fn view(&self) -> Result<SettingsView, SaveError> {
        let next = self.next.lock().map_err(|_| SaveError::Poisoned)?.clone();
        Ok(SettingsView {
            fields: fields(&next),
            values: next.configured.clone(),
            origins: next
                .origins
                .iter()
                .map(|(key, origin)| (key.clone(), origin.to_string()))
                .collect(),
            restarting: self.restarting(),
        })
    }

    /// Checks `set` (dotted key to value) and `reset` (dotted keys, removed from the file so
    /// they take their default) over what the last save wrote, as the next start would; writes
    /// nothing. The file itself is read at a start only. Blocks on file I/O.
    pub fn prepare(
        &self,
        set: BTreeMap<String, Value>,
        reset: Vec<String>,
    ) -> Result<Prepared, Vec<ValidationError>> {
        self.prepare_onto(&BTreeMap::new(), set, reset)
    }

    /// [`Self::prepare`], with each key in `was` read as given there: only what the save changes
    /// of it is set, and one changed since is refused at that key.
    pub fn prepare_onto(
        &self,
        was: &BTreeMap<String, Value>,
        mut set: BTreeMap<String, Value>,
        reset: Vec<String>,
    ) -> Result<Prepared, Vec<ValidationError>> {
        let refused = |error: SaveError| vec![ValidationError::new("", error.to_string())];
        let next = self
            .next
            .lock()
            .map_err(|_| refused(SaveError::Poisoned))?
            .clone();
        let all = fields(&next);
        let keys: Vec<String> = set.keys().chain(&reset).cloned().collect();
        let mut errors = Vec::new();
        for (key, was) in was {
            let now = path_of(&next.configured, key).unwrap_or(&Value::Null);
            if let Some(value) = set.get_mut(key) {
                match merge(was, value, now) {
                    Ok(merged) => *value = merged,
                    Err(clashes) => errors.extend((clashes.iter()).map(|clash| {
                        let dot = if clash.is_empty() { "" } else { "." };
                        ValidationError::new(format!("{key}{dot}{clash}"), CHANGED_SINCE)
                    })),
                }
            } else if now != was && reset.contains(key) {
                errors.push(ValidationError::new(key, CHANGED_SINCE));
            }
        }
        for (key, value) in &mut set {
            if let Some(field) = find(&all, key) {
                next.take_own_secrets(field, key, value);
                errors.extend(field.errors(key, value));
            }
        }
        for key in &keys {
            if find(&all, key).is_none() {
                errors.push(ValidationError::new(key, NO_SUCH_SETTING));
                continue;
            }
            // A key above a pinned one would replace it with its parent. A Secret field is
            // never pinned: it is filled on the page, never by the environment.
            let secret = find(&all, key).is_some_and(|field| field.shape == Shape::Secret);
            if let Some(why) = listed(key, &next.pinned).filter(|_| !secret) {
                errors.push(ValidationError::new(
                    key,
                    format!("This setting is pinned: {why}"),
                ));
            }
        }
        if !errors.is_empty() {
            return Err(errors);
        }
        let base = next.file().clone();
        let mut file = base.clone();
        for (key, value) in set {
            set_path(&mut file, &key, value);
        }
        for key in &reset {
            remove_path(&mut file, key);
        }
        for key in &keys {
            fill_groups(&all, &base, &mut file, key);
        }
        // What a start leaves out is written out of the file: a Secret field holding no
        // Secret's name.
        let built = next.with_file(file.clone()).map_err(by_key)?;
        let file_origin = Origin::File(next.path());
        let left_out: Vec<&String> = (built.not_secret_names.iter())
            .filter(|(_, origin)| **origin == file_origin)
            .map(|(key, _)| key)
            .collect();
        let built = if left_out.is_empty() {
            built
        } else {
            for key in left_out {
                remove_path(&mut file, key);
            }
            next.with_file(file).map_err(by_key)?
        };
        // One there before the save refuses no save about something else.
        let mut caused: Vec<ValidationError> = (built.needs.iter())
            .filter(|need| !next.needs.contains(need))
            .map(|need| need.refusal.clone())
            .collect();
        caused.extend(built.validate_save(&next));
        if !caused.is_empty() {
            return Err(caused);
        }
        // A value the file already holds, or a reset of a key it lacks, changes nothing.
        let keys: Vec<String> = keys
            .into_iter()
            .filter(|key| path_of(&base, key) != path_of(built.file(), key))
            .collect();
        let secrets = secret_keys(&all);
        let null = Value::Null;
        let value =
            |tree: &Map<String, Value>, key: &str| path_of(tree, key).unwrap_or(&null).clone();
        // Values in force, defaults included. A key set to the value it already took still
        // reads, from and to alike, so the Event names every key the file changed.
        let values = (keys.iter())
            .flat_map(|key| {
                let (from, to) = (value(&next.configured, key), value(&built.configured, key));
                let changed = changed_values(key, &from, &to, &secrets);
                if changed.is_empty() {
                    vec![ChangedValue::new(key.clone(), &from, &to, &secrets)]
                } else {
                    changed
                }
            })
            .collect();
        Ok(Prepared {
            base,
            next: built,
            keys,
            changed: values,
        })
    }

    /// What [`Self::commit`] refuses before it writes: another save since this one was
    /// checked. A caller writing something else first checks this before it.
    pub fn can_commit(&self, prepared: &Prepared) -> Result<(), SaveError> {
        let next = self.next.lock().map_err(|_| SaveError::Poisoned)?;
        unchanged(&next, prepared)
    }

    /// Writes the file `prepared` checked, unless another save came since. Blocks on file I/O.
    pub fn commit(
        &self,
        prepared: Prepared,
    ) -> Result<(Vec<String>, Vec<ChangedValue>), SaveError> {
        let mut next = self.next.lock().map_err(|_| SaveError::Poisoned)?;
        unchanged(&next, &prepared)?;
        let body = if prepared.next.file().is_empty() {
            String::new()
        } else {
            serde_saphyr::to_string(prepared.next.file())
                .map_err(|error| SaveError::Serialize(error.to_string()))?
        };
        let mut in_force = self.in_force.lock().map_err(|_| SaveError::Poisoned)?;
        write_atomically(&next.path(), &format!("{HEADER}{body}"))?;
        *next = prepared.next;
        let changed = changed_fields(
            &Value::Object(in_force.clone()),
            &Value::Object(next.configured.clone()),
        );
        // Latched: once `serve` is going down, a save back to the running values still
        // answers `restarting`, and a later save does not move the restart. A save that
        // restarts publishes nothing: no reader sees half of it. Inside a pinned key only a
        // Secret field changes, which a restart applies.
        if !self.restarting() {
            let restart = changed.iter().any(|key| {
                listed(key, &next.restarts).is_some() || listed(key, &next.pinned).is_some()
            });
            if !restart {
                for (section, value) in &next.configured {
                    if in_force.get(section) != Some(value) {
                        next.publish(section);
                    }
                }
                in_force.clone_from(&next.configured);
            }
            self.restart
                .send_replace(restart.then(|| Instant::now() + RESTART_HOLD));
        }
        Ok((prepared.keys, prepared.changed))
    }
}

impl Prepared {
    /// Every section as the save would leave it, as [`SettingsView::values`].
    pub fn values(&self) -> &Map<String, Value> {
        &self.next.configured
    }
}

/// Why `listed` names `key`, a key inside it, or a key around it.
fn listed<'a>(key: &str, listed: &'a BTreeMap<String, String>) -> Option<&'a String> {
    listed.iter().find_map(|(entry, why)| {
        let related = entry == key
            || entry.starts_with(&format!("{key}."))
            || key.starts_with(&format!("{entry}."));
        related.then_some(why)
    })
}

/// Another save since `prepared` was checked: writing would lose it.
fn unchanged(next: &Effective, prepared: &Prepared) -> Result<(), SaveError> {
    if *next.file() != prepared.base {
        return Err(SaveError::Conflict);
    }
    Ok(())
}

fn by_key(errors: Vec<SettingsError>) -> Vec<ValidationError> {
    errors
        .into_iter()
        .flat_map(|error| match error {
            SettingsError::Invalid { key, message, .. } => vec![ValidationError::new(key, message)],
            SettingsError::Unknown(unknown) => (unknown.into_iter())
                .map(|(unknown, origin)| {
                    let message = format!("{origin}: {unknown}");
                    ValidationError::new(unknown.key, message)
                })
                .collect(),
            other => vec![ValidationError::new("", other.to_string())],
        })
        .collect()
}

/// Every section as a `group`, each Field with its default and whether it is pinned.
fn fields(effective: &Effective) -> Vec<Field> {
    let empty = Map::new();
    let definitions = effective
        .schema
        .get("$defs")
        .and_then(Value::as_object)
        .unwrap_or(&empty);
    let schema = Value::Object(effective.schema.clone());
    let defaults = Value::Object(effective.defaults.clone());
    let mut fields = fields_of(&schema, definitions, "", Some(&defaults));
    for field in &mut fields {
        mark(field, &effective.pinned, &effective.restarts);
    }
    fields
}

fn mark(field: &mut Field, pinned: &BTreeMap<String, String>, restarts: &BTreeMap<String, String>) {
    if field.pinned.is_none() {
        field.pinned = pinned.get(&field.key).cloned();
    }
    if field.restarts.is_none() {
        field.restarts = restarts.get(&field.key).cloned();
    }
    for child in &mut field.fields {
        child.pinned.clone_from(&field.pinned);
        child.restarts.clone_from(&field.restarts);
        mark(child, pinned, restarts);
    }
    // A list, map or value of many shapes is saved whole: marked if anything in it is.
    if matches!(field.shape, Shape::List | Shape::Map | Shape::Any) {
        let inside = |listed: &BTreeMap<String, String>| {
            let inside = format!("{}.", field.key);
            (listed.iter())
                .find(|(key, _)| key.starts_with(&inside))
                .map(|(_, why)| why.clone())
        };
        if field.pinned.is_none() {
            field.pinned = inside(pinned);
        }
        if field.restarts.is_none() {
            field.restarts = inside(restarts);
        }
    }
    // Not even inside a pinned group: the page fills every Secret.
    if field.shape == Shape::Secret {
        field.pinned = None;
    }
    // No save changes a pinned key, an environment variable's included.
    if field.pinned.is_some() {
        field.restarts = None;
    }
}

/// Every Secret field's dotted key, and every list or map of them.
fn secret_keys(fields: &[Field]) -> Vec<String> {
    let mut keys = Vec::new();
    for field in fields {
        let item = field.item.as_ref().map(|item| item.shape);
        if field.shape == Shape::Secret || item == Some(Shape::Secret) {
            keys.push(field.key.clone());
        }
        keys.extend(secret_keys(&field.fields));
    }
    keys
}

fn find<'a>(fields: &'a [Field], key: &str) -> Option<&'a Field> {
    fields.iter().find_map(|field| {
        if field.key == key {
            Some(field)
        } else if key.starts_with(&format!("{}.", field.key)) {
            find(&field.fields, key)
        } else {
            None
        }
    })
}

fn path_of<'a>(tree: &'a Map<String, Value>, key: &str) -> Option<&'a Value> {
    match key.split_once('.') {
        None => tree.get(key),
        Some((head, rest)) => match tree.get(head) {
            Some(Value::Object(map)) => path_of(map, rest),
            _ => None,
        },
    }
}

/// A group around `key` whose type has no default needs every required key in the file. The
/// group is kept as the file holds it; where `base` lacks it, the defaults fill it, optional
/// keys included. A reset key takes its default.
fn fill_groups(
    fields: &[Field],
    base: &Map<String, Value>,
    file: &mut Map<String, Value>,
    key: &str,
) {
    for field in fields {
        let own = format!("{}.", field.key);
        if !key.starts_with(&own) {
            continue;
        }
        let new = path_of(base, &field.key).is_none();
        if let (true, Some(Value::Object(group))) = (
            field.fields.iter().any(|child| child.required),
            path_of_mut(file, &field.key),
        ) {
            for child in &field.fields {
                let (Some(name), Some(default)) = (child.key.strip_prefix(&own), &child.default)
                else {
                    continue;
                };
                if (child.required || new || child.key == key) && !default.is_null() {
                    group.entry(name).or_insert_with(|| default.clone());
                }
            }
        }
        fill_groups(&field.fields, base, file, key);
    }
}

fn path_of_mut<'a>(tree: &'a mut Map<String, Value>, key: &str) -> Option<&'a mut Value> {
    match key.split_once('.') {
        None => tree.get_mut(key),
        Some((head, rest)) => match tree.get_mut(head) {
            Some(Value::Object(map)) => path_of_mut(map, rest),
            _ => None,
        },
    }
}

pub(crate) fn set_path(tree: &mut Map<String, Value>, key: &str, value: Value) {
    let Some((head, rest)) = key.split_once('.') else {
        tree.insert(key.to_owned(), value);
        return;
    };
    let inner = tree.entry(head.to_owned()).or_insert(Value::Null);
    if !inner.is_object() {
        *inner = Value::Object(Map::new());
    }
    if let Value::Object(map) = inner {
        set_path(map, rest, value);
    }
}

/// Also drops a mapping left empty, so the file holds only what was saved.
pub(crate) fn remove_path(tree: &mut Map<String, Value>, key: &str) {
    let Some((head, rest)) = key.split_once('.') else {
        tree.remove(key);
        return;
    };
    if let Some(Value::Object(map)) = tree.get_mut(head) {
        remove_path(map, rest);
        if map.is_empty() {
            tree.remove(head);
        }
    }
}

/// Renames the section `old` of [`SETTINGS_FILE`] in `state` to `new`, before settings load:
/// for a section a later build renamed. `true` when it wrote. A file setting both is refused.
/// Blocks on file I/O.
pub fn rename_section_before_load(state: &Path, old: &str, new: &str) -> Result<bool, SaveError> {
    let mut file = crate::settings::read_file(state)?;
    let Some(section) = file.remove(old) else {
        return Ok(false);
    };
    let path = state.join(SETTINGS_FILE);
    if file.contains_key(new) {
        return Err(SaveError::BothSections {
            path,
            old: old.to_owned(),
            new: new.to_owned(),
        });
    }
    file.insert(new.to_owned(), section);
    let body =
        serde_saphyr::to_string(&file).map_err(|error| SaveError::Serialize(error.to_string()))?;
    write_atomically(&path, &format!("{HEADER}{body}"))?;
    Ok(true)
}

/// What `keys` of `section` in [`SETTINGS_FILE`] hold, before settings load: for keys a
/// later build removed, whose values move elsewhere before
/// [`remove_keys_before_load`] drops them. Blocks on file I/O.
pub fn keys_before_load(
    state: &Path,
    section: &str,
    keys: &[&str],
) -> Result<Map<String, Value>, SaveError> {
    let file = crate::settings::read_file(state)?;
    let held = (file.get(section).and_then(Value::as_object)).map_or_else(Map::new, |held| {
        let wanted = |(key, _): &(&String, &Value)| keys.contains(&key.as_str());
        let held = held.iter().filter(wanted);
        held.map(|(key, value)| (key.clone(), value.clone()))
            .collect()
    });
    Ok(held)
}

/// Drops `keys` from `section` of [`SETTINGS_FILE`] in `state`, and the section once empty.
/// `true` when it wrote. Blocks on file I/O.
pub fn remove_keys_before_load(
    state: &Path,
    section: &str,
    keys: &[&str],
) -> Result<bool, SaveError> {
    let mut file = crate::settings::read_file(state)?;
    let Some(held) = file.get_mut(section).and_then(Value::as_object_mut) else {
        return Ok(false);
    };
    let before = held.len();
    held.retain(|key, _| !keys.contains(&key.as_str()));
    if held.len() == before {
        return Ok(false);
    }
    if held.is_empty() {
        file.remove(section);
    }
    let body =
        serde_saphyr::to_string(&file).map_err(|error| SaveError::Serialize(error.to_string()))?;
    write_atomically(&state.join(SETTINGS_FILE), &format!("{HEADER}{body}"))?;
    Ok(true)
}

/// Gives `section` of [`SETTINGS_FILE`] in `state` the shape `rewrite` returns, before settings
/// load: for keys a later build renamed. `None` leaves it. `true` when it wrote. Blocks on file
/// I/O.
pub fn rewrite_section_before_load(
    state: &Path,
    section: &str,
    rewrite: impl FnOnce(&Value) -> Option<Value>,
) -> Result<bool, SaveError> {
    rewrite_before_load(state, |file| {
        let Some(rewritten) = file.get(section).and_then(rewrite) else {
            return false;
        };
        file.insert(section.to_owned(), rewritten);
        true
    })
}

/// [`rewrite_section_before_load`] for keys that move between sections: `rewrite` edits the
/// whole file and says whether it did.
pub fn rewrite_before_load(
    state: &Path,
    rewrite: impl FnOnce(&mut Map<String, Value>) -> bool,
) -> Result<bool, SaveError> {
    let mut file = crate::settings::read_file(state)?;
    if !rewrite(&mut file) {
        return Ok(false);
    }
    let body =
        serde_saphyr::to_string(&file).map_err(|error| SaveError::Serialize(error.to_string()))?;
    write_atomically(&state.join(SETTINGS_FILE), &format!("{HEADER}{body}"))?;
    Ok(true)
}

/// Write beside, then rename: a reader sees the old file or the new one, never half.
/// The file is its owner's alone.
fn write_atomically(path: &Path, text: &str) -> Result<(), SaveError> {
    let io_error = |source| SaveError::Io {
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
    disk::sync(&file).map_err(io_error)?;
    confined::rename(folder, &temporary, path).map_err(io_error)
}

#[cfg(test)]
mod tests {
    use schemars::JsonSchema;
    use serde::Deserialize;
    use serde_json::json;

    use super::*;
    use crate::{Live, SETTINGS_FILE, Settings, SettingsSection};

    #[derive(Debug, Serialize, Deserialize, JsonSchema)]
    #[serde(default, deny_unknown_fields)]
    struct Radarr {
        url: String,
        /// Unset by default, as `qbittorrent.url` is.
        client: Option<String>,
        workers: u32,
        path: String,
        limit: Limit,
    }

    #[derive(Debug, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    struct Limit {
        per_minute: u32,
        burst: u32,
        /// Unset when the file leaves it out, as a Rate limit's `daily` is.
        #[serde(default)]
        daily: Option<u32>,
    }

    impl Default for Radarr {
        fn default() -> Self {
            Self {
                url: "http://default".to_owned(),
                client: None,
                workers: 1,
                path: "radarr.db".to_owned(),
                limit: Limit {
                    per_minute: 60,
                    burst: 5,
                    daily: Some(1000),
                },
            }
        }
    }

    impl SettingsSection for Radarr {
        const KEY: &'static str = "radarr";
        const PINNED: &'static [(&'static str, &'static str)] = &[("path", "moves the store")];
        const RESTART: &'static [(&'static str, &'static str)] =
            &[("workers", "Read once at start")];

        fn validate(&self) -> Vec<ValidationError> {
            if self.workers > 10 {
                return vec![ValidationError::new("radarr.workers", "at most 10")];
            }
            Vec::new()
        }
    }

    const FILE: &str = "radarr:\n  url: http://file\n  client: http://client\n";

    fn write(dir: &Path, text: &str) {
        fs::write(dir.join(SETTINGS_FILE), text).unwrap();
    }

    fn text(dir: &Path) -> String {
        fs::read_to_string(dir.join(SETTINGS_FILE)).unwrap()
    }

    /// As a start reads them: the file and `BOWERBIRD_RADARR__LIMIT__BURST`.
    fn start(dir: &Path) -> Result<SavedSettings, SettingsError> {
        start_live(dir).map(|(saved, _)| saved)
    }

    fn start_live(dir: &Path) -> Result<(SavedSettings, Live<Radarr>), SettingsError> {
        let environment = [("BOWERBIRD_RADARR__LIMIT__BURST".to_owned(), "7".to_owned())];
        let file = fs::read_to_string(dir.join(SETTINGS_FILE)).ok();
        let mut settings = Settings::from_sources(dir, file.as_deref(), environment)?;
        let live = settings.section::<Radarr>()?;
        Ok((SavedSettings::new(settings.finish()?), live))
    }

    fn started(text: &str) -> (tempfile::TempDir, SavedSettings) {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), text);
        let saved = start(dir.path()).unwrap();
        (dir, saved)
    }

    fn save(saved: &SavedSettings, set: Value, reset: &[&str]) -> Result<(), Vec<ValidationError>> {
        let set: BTreeMap<String, Value> = serde_json::from_value(set).unwrap();
        let reset = reset.iter().map(|key| (*key).to_owned()).collect();
        let prepared = saved.prepare(set, reset)?;
        saved.commit(prepared).unwrap();
        Ok(())
    }

    fn fields_with_errors(errors: Vec<ValidationError>) -> Vec<String> {
        errors.into_iter().map(|error| error.field).collect()
    }

    #[test]
    fn a_save_tells_each_keys_value_before_and_after() {
        let (_dir, saved) = started(FILE);
        let told = |set: Value, reset: &[&str]| {
            let set: BTreeMap<String, Value> = serde_json::from_value(set).unwrap();
            let reset = reset.iter().map(|key| (*key).to_owned()).collect();
            let (_, values) = saved.commit(saved.prepare(set, reset).unwrap()).unwrap();
            (values.into_iter())
                .map(|value| (value.key, value.from, value.to))
                .collect::<Vec<_>>()
        };
        let url = |from: &str, to: &str| ("radarr.url".to_owned(), json!(from), json!(to));
        assert_eq!(
            told(json!({"radarr.url": "http://saved"}), &[]),
            [url("http://file", "http://saved")]
        );
        assert_eq!(
            told(json!({}), &["radarr.url"]),
            [url("http://saved", "http://default")]
        );
        assert_eq!(
            told(json!({"radarr.workers": 1}), &[]),
            [("radarr.workers".to_owned(), json!(1), json!(1))]
        );
    }

    #[test]
    fn a_saved_value_outlasts_a_restart_and_makes_serve_restart() {
        let (dir, saved) = started(FILE);
        let restart = saved.restart();
        save(&saved, json!({"radarr.workers": 1}), &[]).unwrap();
        assert!(
            restart.borrow().is_none(),
            "the value it runs with: nothing to restart for"
        );
        save(
            &saved,
            json!({"radarr.workers": 5, "radarr.url": "http://saved"}),
            &[],
        )
        .unwrap();
        assert!(restart.borrow().is_some());
        let view = saved.view().unwrap();
        assert_eq!(view.values["radarr"]["workers"], 5);
        assert!(view.restarting);
        assert!(
            view.origins["radarr.url"].starts_with("file "),
            "{:?}",
            view.origins
        );
        drop(restart);
        assert!(!saved.view().unwrap().restarting, "no serve holds it");
        let names: Vec<String> = fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, [SETTINGS_FILE], "one settings file");

        let restarted = start(dir.path()).unwrap();
        let _serve = restarted.restart();
        let view = restarted.view().unwrap();
        assert_eq!(view.values["radarr"]["url"], "http://saved");
        assert_eq!(view.values["radarr"]["workers"], 5);
        assert_eq!(view.values["radarr"]["client"], "http://client");
        assert!(!view.restarting);
    }

    #[tokio::test]
    async fn a_save_applies_at_once_unless_it_changes_a_restart_key() {
        let fresh = || {
            let dir = tempfile::tempdir().unwrap();
            write(dir.path(), FILE);
            let (saved, live) = start_live(dir.path()).unwrap();
            (dir, saved, live)
        };
        let (_dir, saved, mut live) = fresh();
        let serve = saved.restart();
        let view = saved.view().unwrap();
        let radarr = view.fields.iter().find(|f| f.key == "radarr").unwrap();
        let restarts = |key: &str| {
            let field = radarr.fields.iter().find(|f| f.key == key).unwrap();
            field.restarts.clone()
        };
        assert_eq!(
            restarts("radarr.workers").as_deref(),
            Some("Read once at start")
        );
        assert_eq!(restarts("radarr.url"), None);
        assert_eq!(restarts("radarr.path"), None, "pinned instead");

        save(&saved, json!({"radarr.url": "http://live"}), &[]).unwrap();
        assert!(live.changed().await);
        assert_eq!(live.get().url, "http://live");
        assert!(serve.borrow().is_none(), "applied at once");

        save(&saved, json!({"radarr.workers": 5}), &[]).unwrap();
        assert!(serve.borrow().is_some());
        assert_eq!(live.get().workers, 1, "a restart applies it");
        save(&saved, json!({"radarr.url": "http://after"}), &[]).unwrap();
        assert_eq!(live.get().url, "http://live", "the restart is pending");

        let (_dir, saved, live) = fresh();
        let serve = saved.restart();
        save(
            &saved,
            json!({"radarr.url": "http://half", "radarr.workers": 5}),
            &[],
        )
        .unwrap();
        assert!(serve.borrow().is_some());
        assert_eq!(live.get().url, "http://file", "nothing of it is published");
    }

    /// Reset on a key the file set wrote null over it once, and turned the download client off:
    /// a reset removes the key, and only it.
    #[test]
    fn a_reset_removes_the_key_from_the_file() {
        let (dir, saved) = started(FILE);
        save(&saved, json!({}), &["radarr.url"]).unwrap();
        let written = text(dir.path());
        assert!(!written.contains("url: http://file"), "{written}");
        assert!(!written.contains("null"), "{written}");
        assert!(written.contains("client: http://client"), "{written}");
        let view = start(dir.path()).unwrap().view().unwrap();
        assert_eq!(view.values["radarr"]["url"], "http://default");
        assert_eq!(view.values["radarr"]["client"], "http://client");
        assert!(!view.origins.contains_key("radarr.url"));

        save(&saved, json!({}), &["radarr.client"]).unwrap();
        let view = start(dir.path()).unwrap().view().unwrap();
        assert_eq!(view.values["radarr"]["client"], Value::Null);
        assert!(
            !text(dir.path()).contains("radarr"),
            "the emptied section goes"
        );
    }

    #[test]
    fn errors_name_their_key_and_nothing_is_saved() {
        let (dir, saved) = started(FILE);
        let errors = save(
            &saved,
            json!({"radarr.url": "http://half", "radarr.workers": 11}),
            &[],
        )
        .unwrap_err();
        assert_eq!(fields_with_errors(errors), ["radarr.workers"]);
        let errors = save(&saved, json!({"radarr.workers": "many"}), &[]).unwrap_err();
        assert_eq!(fields_with_errors(errors), ["radarr.workers"]);
        let errors = save(&saved, json!({"radarr.nope": 1}), &[]).unwrap_err();
        assert_eq!(fields_with_errors(errors), ["radarr.nope"]);
        assert_eq!(saved.view().unwrap().values["radarr"]["url"], "http://file");
        assert_eq!(text(dir.path()), FILE, "nothing written");
    }

    #[test]
    fn pinned_keys_are_refused() {
        let (_dir, saved) = started(FILE);
        let errors = save(
            &saved,
            json!({"radarr.path": "elsewhere.db", "radarr.limit.burst": 9}),
            &[],
        )
        .unwrap_err();
        assert_eq!(
            fields_with_errors(errors),
            ["radarr.limit.burst", "radarr.path"]
        );
        let view = saved.view().unwrap();
        let radarr = view.fields.iter().find(|f| f.key == "radarr").unwrap();
        let field = |key: &str| radarr.fields.iter().find(|f| f.key == key).unwrap();
        assert_eq!(
            field("radarr.path").pinned.as_deref(),
            Some("moves the store")
        );
        assert_eq!(field("radarr.path").default, Some(json!("radarr.db")));
        let limit = field("radarr.limit");
        let burst = limit.fields.iter().find(|f| f.key == "radarr.limit.burst");
        assert_eq!(
            burst.unwrap().pinned.as_deref(),
            Some("set by environment BOWERBIRD_RADARR__LIMIT__BURST")
        );
    }

    #[test]
    fn a_parent_of_a_pinned_key_is_refused() {
        let (dir, saved) = started(FILE);
        let errors = save(&saved, json!({"radarr": {"path": "x"}}), &[]).unwrap_err();
        assert_eq!(fields_with_errors(errors), ["radarr"]);
        let errors = save(&saved, json!({}), &["radarr"]).unwrap_err();
        assert_eq!(fields_with_errors(errors), ["radarr"]);
        assert_eq!(text(dir.path()), FILE, "nothing written");
    }

    /// The file is read at a start only: what is put in it since goes with the next save.
    #[test]
    fn a_save_writes_the_whole_file_whatever_it_holds() {
        for (on_disk, held) in [
            ("a hand edit", "radarr:\n  url: http://edited\n"),
            ("broken YAML", "radarr: [\n"),
            ("unknown names", "gone:\n  key: 1\nradarr:\n  nmae: x\n"),
            ("nothing", ""),
        ] {
            let (dir, saved) = started(FILE);
            write(dir.path(), held);
            let answer = save(&saved, json!({"radarr.workers": 2}), &[]);
            assert!(answer.is_ok(), "{on_disk}: {answer:?}");
            let view = start(dir.path()).unwrap().view().unwrap();
            let radarr = &view.values["radarr"];
            assert_eq!(radarr["url"], "http://file", "{on_disk}");
            assert_eq!(radarr["client"], "http://client", "{on_disk}");
            assert_eq!(radarr["workers"], 2, "{on_disk}");
        }
    }

    /// The file reads as it did before the first save, so only memory knows of that save.
    #[test]
    fn two_saves_checked_together_do_not_overwrite_each_other() {
        let (dir, saved) = started(FILE);
        let prepare = |key: &str, value: Value| {
            let set = BTreeMap::from([(key.to_owned(), value)]);
            saved.prepare(set, Vec::new()).unwrap()
        };
        let first = prepare("radarr.url", json!("http://first"));
        let second = prepare("radarr.workers", json!(2));
        saved.commit(first).unwrap();
        write(dir.path(), FILE);
        assert!(matches!(
            saved.can_commit(&second),
            Err(SaveError::Conflict)
        ));
        assert!(matches!(saved.commit(second), Err(SaveError::Conflict)));

        saved.commit(prepare("radarr.workers", json!(2))).unwrap();
        let radarr = &start(dir.path()).unwrap().view().unwrap().values["radarr"];
        assert_eq!(radarr["url"], "http://first", "the first save is kept");
        assert_eq!(radarr["workers"], 2);
    }

    /// The Settings page saves each changed key alone.
    #[test]
    fn one_key_of_a_group_without_a_default_starts_from_its_value_in_force() {
        let (dir, saved) = started("");
        save(&saved, json!({"radarr.limit.per_minute": 9}), &[]).unwrap();
        let limit = json!({"per_minute": 9, "burst": 7, "daily": 1000});
        assert_eq!(saved.view().unwrap().values["radarr"]["limit"], limit);
        assert_eq!(
            start(dir.path()).unwrap().view().unwrap().values["radarr"]["limit"],
            limit
        );

        write(
            dir.path(),
            "radarr:\n  limit:\n    per_minute: 9\n    burst: 5\n",
        );
        let saved = start(dir.path()).unwrap();
        save(&saved, json!({"radarr.limit.per_minute": 8}), &[]).unwrap();
        let values = start(dir.path()).unwrap().view().unwrap().values;
        assert_eq!(
            values["radarr"]["limit"]["daily"],
            Value::Null,
            "the file's value in force"
        );

        save(&saved, json!({}), &["radarr.limit.per_minute"]).unwrap();
        let values = start(dir.path()).unwrap().view().unwrap().values;
        assert_eq!(
            values["radarr"]["limit"]["per_minute"], 60,
            "a reset takes the default"
        );

        save(&saved, json!({}), &["radarr.limit.daily"]).unwrap();
        let values = start(dir.path()).unwrap().view().unwrap().values;
        assert_eq!(
            values["radarr"]["limit"]["daily"], 1000,
            "a reset of an optional key takes its default"
        );
    }

    #[test]
    fn a_known_key_of_the_wrong_type_still_refuses_to_start() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "radarr:\n  workers: many\n");
        let Err(error) = start(dir.path()) else {
            panic!("started");
        };
        let message = error.to_string();
        assert!(
            message.starts_with("radarr.workers (from file "),
            "{message}"
        );
    }

    #[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
    #[serde(default, deny_unknown_fields)]
    struct SignIn {
        key: Option<bowerbird_secrets::SecretName>,
        oidc: Option<Oidc>,
    }

    #[derive(Debug, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    struct Oidc {
        issuer: String,
        client_secret: bowerbird_secrets::SecretName,
    }

    impl SettingsSection for SignIn {
        const KEY: &'static str = "sign_in";
    }

    fn sign_in(environment: &[(&str, &str)]) -> (tempfile::TempDir, SavedSettings, Live<SignIn>) {
        let dir = tempfile::tempdir().unwrap();
        let environment = (environment.iter()).map(|(k, v)| ((*k).to_owned(), (*v).to_owned()));
        let mut settings = Settings::from_sources(dir.path(), None, environment).unwrap();
        let live = settings.section::<SignIn>().unwrap();
        (dir, SavedSettings::new(settings.finish().unwrap()), live)
    }

    /// Whether no save may change `key`. The deepest Field at or around it decides: a Secret field
    /// inside a pinned group is not pinned.
    fn pinned_at(fields: &[Field], key: &str) -> bool {
        let at = |field: &Field| field.key == key || key.starts_with(&format!("{}.", field.key));
        fields.iter().filter(|field| at(field)).any(|field| {
            if field.key != key && field.fields.iter().any(at) {
                pinned_at(&field.fields, key)
            } else {
                field.pinned.is_some()
            }
        })
    }

    /// The environment sets no Secret field, one by one or inside a group it sets
    /// whole. Each is left out, by its key, the start goes on, a required one names
    /// its own place though that Secret is unset, and none reads pinned, so a save fills it.
    #[test]
    fn the_environment_sets_no_secret_field_and_a_save_still_can() {
        let one_by_one = [
            ("BOWERBIRD_SIGN_IN__KEY", "sign_in.key"),
            ("BOWERBIRD_SIGN_IN__OIDC__ISSUER", "https://id.example.com"),
            ("BOWERBIRD_SIGN_IN__OIDC__CLIENT_SECRET", "typed-value"),
        ];
        let whole = [(
            "BOWERBIRD_SIGN_IN__OIDC",
            "{issuer: 'https://id.example.com', client_secret: typed-value}",
        )];
        for (environment, group_pinned) in [(&one_by_one[..], false), (&whole[..], true)] {
            let (_dir, saved, live) = sign_in(environment);
            let running = saved.running();
            let unknown: Vec<(&str, String)> = (running.secrets_in_environment.iter())
                .map(|(key, origin)| (key.as_str(), origin.to_string()))
                .collect();
            let expected: Vec<(&str, String)> = (environment.iter())
                .filter(|(name, _)| !name.ends_with("ISSUER"))
                .map(|(name, _)| {
                    let key = match *name {
                        "BOWERBIRD_SIGN_IN__KEY" => "sign_in.key",
                        _ => "sign_in.oidc.client_secret",
                    };
                    (key, format!("environment {name}"))
                })
                .collect();
            assert_eq!(unknown, expected);
            let section = live.get();
            assert_eq!(section.key, None);
            let oidc = section.oidc.as_ref().unwrap();
            assert_eq!(oidc.issuer, "https://id.example.com");
            assert_eq!(oidc.client_secret.as_str(), "sign_in.oidc.client_secret");

            let view = saved.view().unwrap();
            assert!(pinned_at(&view.fields, "sign_in.oidc.issuer"));
            assert_eq!(pinned_at(&view.fields, "sign_in.oidc"), group_pinned);
            assert!(!pinned_at(&view.fields, "sign_in.oidc.client_secret"));
            assert!(!pinned_at(&view.fields, "sign_in.key"));
            let secret = json!({"sign_in.oidc.client_secret": "sign_in.oidc.client_secret"});
            let set: BTreeMap<String, Value> = serde_json::from_value(secret).unwrap();
            assert!(saved.prepare(set, Vec::new()).is_ok(), "{environment:?}");
            let issuer = json!({"sign_in.oidc.issuer": "https://other.example.com"});
            let set: BTreeMap<String, Value> = serde_json::from_value(issuer).unwrap();
            assert!(saved.prepare(set, Vec::new()).is_err(), "still pinned");
        }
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
