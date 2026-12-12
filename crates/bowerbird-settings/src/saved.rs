use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use bowerbird_core::{ValidationError, confined};
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::{Map, Value};

use crate::field::{Field, Shape, fields_of};
use crate::settings::{Effective, SettingsError, secret_reference};

/// A check that needs more than one section, or what settings cannot see, such as that
/// `wants.default_profile` names a Profile.
pub type SettingsCheck = Box<dyn Fn(&Effective) -> Vec<ValidationError> + Send + Sync>;

/// The running settings and the saved layer over the file: what the next start reads.
pub struct SavedSettings {
    running: Effective,
    next: Mutex<Effective>,
    check: SettingsCheck,
}

#[derive(Debug, thiserror::Error)]
pub enum SaveError {
    #[error("the saved settings changed since this save was checked")]
    Conflict,
    #[error("these settings have no data dir to save to")]
    NoFile,
    #[error("{}: {source}", path.display())]
    Io { path: PathBuf, source: io::Error },
    #[error("cannot write the saved settings as YAML: {0}")]
    Serialize(String),
    #[error("an earlier save panicked")]
    Poisoned,
}

/// A save checked against every section and ready to write.
pub struct Prepared {
    base: Map<String, Value>,
    next: Effective,
    keys: Vec<String>,
}

impl Prepared {
    /// The keys it sets or resets.
    pub fn keys(&self) -> &[String] {
        &self.keys
    }
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct SettingsView {
    /// One `group` per section.
    pub fields: Vec<Field>,
    /// Every section as the next start reads it, before paths resolve. Secrets show as
    /// their reference.
    pub values: Map<String, Value>,
    /// Where each value that is not a default came from, by dotted key.
    pub origins: BTreeMap<String, String>,
    /// Keys whose saved value the running process does not use until it restarts.
    pub restart: Vec<String>,
}

impl SavedSettings {
    pub fn new(running: Effective) -> Self {
        Self {
            next: Mutex::new(running.clone()),
            running,
            check: Box::new(|_| Vec::new()),
        }
    }

    pub fn with_check(mut self, check: SettingsCheck) -> Self {
        self.check = check;
        self
    }

    pub fn running(&self) -> &Effective {
        &self.running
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
            restart: changed(&self.running.configured, &next.configured),
        })
    }

    /// Checks `set` (dotted key to value) and `reset` (dotted keys, back to their
    /// default) over the saved layer, as the next start would; writes nothing. Blocks on
    /// reading secret files.
    pub fn prepare(
        &self,
        set: BTreeMap<String, Value>,
        reset: Vec<String>,
    ) -> Result<Prepared, Vec<ValidationError>> {
        let next = self
            .next
            .lock()
            .map_err(|_| vec![ValidationError::new("", SaveError::Poisoned.to_string())])?
            .clone();
        let all = fields(&next);
        let keys: Vec<String> = set.keys().chain(&reset).cloned().collect();
        let mut errors = Vec::new();
        for key in &keys {
            if find(&all, key).is_none() {
                errors.push(ValidationError::new(key, "no such setting"));
                continue;
            }
            // A key above a locked one would replace it with its parent.
            let above = format!("{key}.");
            if let Some((_, why)) = next.locked.iter().find(|(locked, _)| {
                *locked == key
                    || locked.starts_with(&above)
                    || key.starts_with(&format!("{locked}."))
            }) {
                errors.push(ValidationError::new(key, format!("locked: {why}")));
            }
        }
        if !errors.is_empty() {
            return Err(errors);
        }
        let base = next.saved().clone();
        let mut saved = base.clone();
        for (key, value) in set {
            set_path(&mut saved, &key, value);
        }
        for key in &reset {
            remove_path(&mut saved, key);
        }
        let mut built = next.with_saved(saved.clone()).map_err(by_key)?;
        // The file may set it too: then the default has to be saved over it.
        let mut again = false;
        for key in &reset {
            let default = value_at(&built.defaults, key).cloned();
            if value_at(&built.configured, key) != default.as_ref() {
                set_path(&mut saved, key, default.unwrap_or(Value::Null));
                again = true;
            }
        }
        if again {
            built = next.with_saved(saved).map_err(by_key)?;
        }
        let errors = (self.check)(&built);
        if !errors.is_empty() {
            return Err(errors);
        }
        Ok(Prepared {
            base,
            next: built,
            keys,
        })
    }

    /// What [`Self::commit`] refuses before it writes: another save came between, or
    /// there is no file. A caller writing something else first checks this before it.
    pub fn can_commit(&self, prepared: &Prepared) -> Result<(), SaveError> {
        let next = self.next.lock().map_err(|_| SaveError::Poisoned)?;
        saved_path(&next, prepared).map(|_| ())
    }

    /// Writes the saved layer `prepared` checked, unless another save came between.
    /// Blocks on file I/O.
    pub fn commit(&self, prepared: Prepared) -> Result<Vec<String>, SaveError> {
        let mut next = self.next.lock().map_err(|_| SaveError::Poisoned)?;
        let path = saved_path(&next, &prepared)?;
        let body = serde_saphyr::to_string(prepared.next.saved())
            .map_err(|error| SaveError::Serialize(error.to_string()))?;
        let text = format!(
            "# Written by settings_save: over settings.yaml, under the environment and flags.\n{body}"
        );
        write_atomically(&path, &text)?;
        *next = prepared.next;
        Ok(prepared.keys)
    }
}

fn saved_path(next: &Effective, prepared: &Prepared) -> Result<PathBuf, SaveError> {
    if next.saved() != &prepared.base {
        return Err(SaveError::Conflict);
    }
    Ok(next.saved_path().ok_or(SaveError::NoFile)?.to_owned())
}

fn by_key(errors: Vec<SettingsError>) -> Vec<ValidationError> {
    errors
        .into_iter()
        .map(|error| match error {
            SettingsError::Invalid { key, message, .. } => ValidationError::new(key, message),
            other => ValidationError::new("", other.to_string()),
        })
        .collect()
}

/// Every section as a `group`, each Field with its default, whether it is locked, and
/// that it waits for a restart.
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
        mark(field, &effective.locked);
    }
    fields
}

fn mark(field: &mut Field, locked: &BTreeMap<String, String>) {
    field.restart = true;
    if field.locked.is_none() {
        field.locked = locked.get(&field.key).cloned();
    }
    let inherited = field.locked.clone();
    for child in &mut field.fields {
        child.locked = inherited.clone();
        mark(child, locked);
    }
    // A list, map or value of many shapes is saved whole: locked if anything in it is.
    if matches!(field.shape, Shape::List | Shape::Map | Shape::Any) && field.locked.is_none() {
        let inside = format!("{}.", field.key);
        field.locked = locked
            .iter()
            .find(|(key, _)| key.starts_with(&inside))
            .map(|(_, why)| why.clone());
    }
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

fn value_at<'a>(tree: &'a Map<String, Value>, key: &str) -> Option<&'a Value> {
    let mut segments = key.split('.');
    let first = tree.get(segments.next()?)?;
    segments.try_fold(first, |value, segment| value.get(segment))
}

fn set_path(tree: &mut Map<String, Value>, key: &str, value: Value) {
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
fn remove_path(tree: &mut Map<String, Value>, key: &str) {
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

/// Dotted keys of every leaf that differs; a secret's reference and a list are one leaf.
fn changed(before: &Map<String, Value>, after: &Map<String, Value>) -> Vec<String> {
    let mut keys = BTreeSet::new();
    for (key, value) in before {
        leaves(key, value, &mut keys);
    }
    for (key, value) in after {
        leaves(key, value, &mut keys);
    }
    keys.into_iter()
        .filter(|key| value_at(before, key) != value_at(after, key))
        .collect()
}

fn leaves(key: &str, value: &Value, out: &mut BTreeSet<String>) {
    match value {
        Value::Object(map) if !map.is_empty() && secret_reference(value).is_none() => {
            for (child, inner) in map {
                leaves(&format!("{key}.{child}"), inner, out);
            }
        }
        _ => {
            out.insert(key.to_owned());
        }
    }
}

/// Write beside, then rename: a reader sees the old file or the new one, never half.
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
    let mut file = fs::File::create(&temporary).map_err(io_error)?;
    file.write_all(text.as_bytes()).map_err(io_error)?;
    file.sync_all().map_err(io_error)?;
    confined::rename(folder, &temporary, path).map_err(io_error)
}

#[cfg(test)]
mod tests {
    use schemars::JsonSchema;
    use serde::Deserialize;
    use serde_json::json;

    use super::*;
    use crate::{Secret, Settings, SettingsSection};

    #[derive(Debug, Serialize, Deserialize, JsonSchema)]
    #[serde(default, deny_unknown_fields)]
    struct Radarr {
        url: String,
        workers: u32,
        path: String,
        api_key: Option<Secret>,
        limit: Limit,
    }

    #[derive(Debug, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    struct Limit {
        per_minute: u32,
        burst: u32,
    }

    impl Default for Radarr {
        fn default() -> Self {
            Self {
                url: "http://default".to_owned(),
                workers: 1,
                path: "radarr.db".to_owned(),
                api_key: None,
                limit: Limit {
                    per_minute: 60,
                    burst: 5,
                },
            }
        }
    }

    impl SettingsSection for Radarr {
        const KEY: &'static str = "radarr";
        const LOCKED: &'static [(&'static str, &'static str)] = &[("path", "moves the store")];

        fn validate(&self) -> Vec<ValidationError> {
            if self.workers > 10 {
                return vec![ValidationError::new("radarr.workers", "10 at most")];
            }
            Vec::new()
        }
    }

    const FILE: &str = "radarr:\n  url: http://file\n";

    /// As a start reads them: the file, `BOWERBIRD_RADARR__LIMIT__BURST`, then the saved file.
    fn start(dir: &Path) -> SavedSettings {
        let environment = [
            (
                "BOWERBIRD_PATHS__DATA_DIR".to_owned(),
                dir.display().to_string(),
            ),
            ("BOWERBIRD_RADARR__LIMIT__BURST".to_owned(), "7".to_owned()),
        ];
        let mut settings =
            Settings::from_sources(Some((Path::new("s.yaml"), FILE)), environment, &[]).unwrap();
        settings.read_saved().unwrap();
        settings.section::<Radarr>().unwrap();
        SavedSettings::new(settings.finish().unwrap())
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
    fn a_saved_value_outlasts_a_restart_and_waits_for_it() {
        let dir = tempfile::tempdir().unwrap();
        let saved = start(dir.path());
        save(
            &saved,
            json!({"radarr.workers": 5, "radarr.url": "http://saved"}),
            &[],
        )
        .unwrap();
        let view = saved.view().unwrap();
        assert_eq!(view.values["radarr"]["workers"], 5);
        assert_eq!(view.restart, ["radarr.url", "radarr.workers"]);
        assert!(
            view.origins["radarr.url"].starts_with("saved "),
            "{:?}",
            view.origins
        );

        let restarted = start(dir.path());
        let view = restarted.view().unwrap();
        assert_eq!(
            view.values["radarr"]["url"], "http://saved",
            "saved wins over the file"
        );
        assert_eq!(view.values["radarr"]["workers"], 5);
        assert!(view.restart.is_empty(), "{:?}", view.restart);
    }

    #[test]
    fn a_reset_returns_the_default_even_over_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let saved = start(dir.path());
        save(&saved, json!({"radarr.workers": 5}), &[]).unwrap();
        save(&saved, json!({}), &["radarr.url", "radarr.workers"]).unwrap();
        let view = start(dir.path()).view().unwrap();
        assert_eq!(view.values["radarr"]["url"], "http://default");
        assert_eq!(view.values["radarr"]["workers"], 1);
    }

    #[test]
    fn errors_name_their_key_and_nothing_is_saved() {
        let dir = tempfile::tempdir().unwrap();
        let saved = start(dir.path());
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
        let view = saved.view().unwrap();
        assert_eq!(view.values["radarr"]["url"], "http://file");
        assert!(
            !dir.path().join(crate::SAVED_FILE).exists(),
            "nothing written"
        );
    }

    #[test]
    fn locked_and_pinned_keys_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let saved = start(dir.path());
        let errors = save(
            &saved,
            json!({"radarr.path": "elsewhere.db", "radarr.limit.burst": 9, "paths.data_dir": "/"}),
            &[],
        )
        .unwrap_err();
        assert_eq!(
            fields_with_errors(errors),
            ["paths.data_dir", "radarr.limit.burst", "radarr.path"]
        );
        let view = saved.view().unwrap();
        let radarr = view.fields.iter().find(|f| f.key == "radarr").unwrap();
        let path = radarr
            .fields
            .iter()
            .find(|f| f.key == "radarr.path")
            .unwrap();
        assert_eq!(path.locked.as_deref(), Some("moves the store"));
        assert_eq!(path.default, Some(json!("radarr.db")));
        assert!(path.restart, "settings apply at the next start");
    }

    #[test]
    fn a_parent_of_a_locked_key_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let saved = start(dir.path());
        let errors = save(&saved, json!({"radarr": {"path": "x"}}), &[]).unwrap_err();
        assert_eq!(fields_with_errors(errors), ["radarr"]);
        let errors = save(&saved, json!({}), &["radarr"]).unwrap_err();
        assert_eq!(fields_with_errors(errors), ["radarr"]);
        assert!(
            !dir.path().join(crate::SAVED_FILE).exists(),
            "nothing written"
        );
    }

    #[test]
    fn a_secret_is_saved_as_its_reference_and_a_value_is_never_kept() {
        let dir = tempfile::tempdir().unwrap();
        let saved = start(dir.path());
        let errors = save(&saved, json!({"radarr.api_key": "hunter2"}), &[]).unwrap_err();
        assert_eq!(errors[0].field, "radarr.api_key");
        assert!(
            !errors[0].message.contains("hunter2"),
            "{}",
            errors[0].message
        );
        assert!(
            !dir.path().join(crate::SAVED_FILE).exists(),
            "nothing written"
        );

        // PATH is set wherever tests run, so the reference resolves.
        save(&saved, json!({"radarr.api_key": {"env": "PATH"}}), &[]).unwrap();
        let path = std::env::var("PATH").unwrap();
        let view = serde_json::to_string(&saved.view().unwrap()).unwrap();
        assert!(view.contains(r#""api_key":{"env":"PATH"}"#), "{view}");
        assert!(!view.contains(&path), "the value never shows");
        let text = fs::read_to_string(dir.path().join(crate::SAVED_FILE)).unwrap();
        assert!(!text.contains(&path), "{text}");
    }
}
