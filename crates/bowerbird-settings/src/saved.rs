use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use bowerbird_core::{ValidationError, confined};
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::{Map, Value};
use tokio::sync::watch;

use crate::field::{Field, Shape, fields_of};
use crate::settings::{Effective, Origin, SettingsError};

/// The running settings and the saved layer over the file: what the next start reads.
pub struct SavedSettings {
    running: Effective,
    next: Mutex<Effective>,
    /// Whether a save made the next start differ from what this process runs with.
    restart: watch::Sender<bool>,
}

#[derive(Debug, thiserror::Error)]
pub enum SaveError {
    #[error("the saved settings changed since this save was checked")]
    Conflict,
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

#[derive(Debug, Serialize, JsonSchema)]
pub struct SettingsView {
    /// One `group` per section.
    pub fields: Vec<Field>,
    /// Every section as the next start reads it, before paths resolve.
    pub values: Map<String, Value>,
    /// Where each value that is not a default came from, by dotted key.
    pub origins: BTreeMap<String, String>,
    /// Keys the files set that this build does not know, by dotted key, with where each
    /// is. A start ignores them; a save keeps them. One in the saved settings is removed
    /// by resetting it.
    pub unknown: BTreeMap<String, String>,
    /// A save changed a value this process runs with, and `serve` is restarting to apply
    /// it.
    pub restarting: bool,
}

impl SavedSettings {
    pub fn new(running: Effective) -> Self {
        Self {
            next: Mutex::new(running.clone()),
            running,
            restart: watch::Sender::new(false),
        }
    }

    /// Turns true once a save changes a value this process runs with. `serve` holds one
    /// and restarts on it; without a holder nothing restarts and the next start applies it.
    pub fn restart(&self) -> watch::Receiver<bool> {
        self.restart.subscribe()
    }

    /// Whether a save is waiting on a restart that a `serve` in this process is making.
    pub fn restarting(&self) -> bool {
        *self.restart.borrow() && self.restart.receiver_count() > 0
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
            unknown: next
                .unknown
                .iter()
                .map(|(key, origin)| (key.clone(), origin.to_string()))
                .collect(),
            restarting: self.restarting(),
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
        for (key, value) in &set {
            if let Some(field) = find(&all, key) {
                errors.extend(field.errors(key, value));
            }
        }
        for key in &keys {
            if find(&all, key).is_none() {
                let message = match next.unknown.get(key) {
                    Some(Origin::Saved(_)) if reset.contains(key) && !set.contains_key(key) => {
                        continue;
                    }
                    Some(origin) if !matches!(origin, Origin::Saved(_)) => {
                        format!("no such setting; remove it from {origin}")
                    }
                    _ => "no such setting".to_owned(),
                };
                errors.push(ValidationError::new(key, message));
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
        Ok(Prepared {
            base,
            next: built,
            keys,
        })
    }

    /// What [`Self::commit`] refuses before it writes: another save came between. A
    /// caller writing something else first checks this before it.
    pub fn can_commit(&self, prepared: &Prepared) -> Result<(), SaveError> {
        let next = self.next.lock().map_err(|_| SaveError::Poisoned)?;
        unchanged(&next, prepared)
    }

    /// Writes the saved layer `prepared` checked, unless another save came between.
    /// Blocks on file I/O.
    pub fn commit(&self, prepared: Prepared) -> Result<Vec<String>, SaveError> {
        let mut next = self.next.lock().map_err(|_| SaveError::Poisoned)?;
        unchanged(&next, &prepared)?;
        let path = next.saved_path().to_owned();
        let body = serde_saphyr::to_string(prepared.next.saved())
            .map_err(|error| SaveError::Serialize(error.to_string()))?;
        let text = format!(
            "# Written by settings_save: over settings.yaml, under the environment and flags.\n{body}"
        );
        write_atomically(&path, &text)?;
        *next = prepared.next;
        // Latched: once `serve` is going down, a save back to the running values still
        // answers `restarting`.
        let restart = self.restarting() || next.configured != self.running.configured;
        self.restart.send_replace(restart);
        Ok(prepared.keys)
    }
}

fn unchanged(next: &Effective, prepared: &Prepared) -> Result<(), SaveError> {
    if next.saved() != &prepared.base {
        return Err(SaveError::Conflict);
    }
    Ok(())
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

/// Every section as a `group`, each Field with its default and whether it is locked.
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
    use crate::{Settings, SettingsSection};

    #[derive(Debug, Serialize, Deserialize, JsonSchema)]
    #[serde(default, deny_unknown_fields)]
    struct Radarr {
        url: String,
        workers: u32,
        path: String,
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
        start_with(dir, FILE).unwrap()
    }

    fn start_with(dir: &Path, file: &str) -> Result<SavedSettings, SettingsError> {
        let environment = [("BOWERBIRD_RADARR__LIMIT__BURST".to_owned(), "7".to_owned())];
        let mut settings =
            Settings::from_sources(dir, Some((Path::new("s.yaml"), file)), environment, &[])?;
        settings.section::<Radarr>()?;
        Ok(SavedSettings::new(settings.finish()?))
    }

    fn saved_text(dir: &Path) -> String {
        fs::read_to_string(dir.join(crate::SAVED_FILE)).unwrap()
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
    fn a_saved_value_outlasts_a_restart_and_makes_serve_restart() {
        let dir = tempfile::tempdir().unwrap();
        let saved = start(dir.path());
        let restart = saved.restart();
        save(&saved, json!({"radarr.workers": 1}), &[]).unwrap();
        assert!(
            !*restart.borrow(),
            "the value it runs with: nothing to restart for"
        );
        save(
            &saved,
            json!({"radarr.workers": 5, "radarr.url": "http://saved"}),
            &[],
        )
        .unwrap();
        assert!(*restart.borrow());
        let view = saved.view().unwrap();
        assert_eq!(view.values["radarr"]["workers"], 5);
        assert!(view.restarting);
        assert!(
            view.origins["radarr.url"].starts_with("saved "),
            "{:?}",
            view.origins
        );
        drop(restart);
        assert!(!saved.view().unwrap().restarting, "no serve holds it");

        let restarted = start(dir.path());
        let _serve = restarted.restart();
        let view = restarted.view().unwrap();
        assert_eq!(
            view.values["radarr"]["url"], "http://saved",
            "saved wins over the file"
        );
        assert_eq!(view.values["radarr"]["workers"], 5);
        assert!(!view.restarting);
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
        let path = radarr
            .fields
            .iter()
            .find(|f| f.key == "radarr.path")
            .unwrap();
        assert_eq!(path.locked.as_deref(), Some("moves the store"));
        assert_eq!(path.default, Some(json!("radarr.db")));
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

    /// What an upgrade that removed or renamed a key leaves behind.
    const UNKNOWN: &str =
        "gone_section:\n  key: 1\nradarr:\n  renamed_key: 2\n  limit:\n    old: 3\n";

    #[test]
    fn an_unknown_key_is_left_out_kept_and_reported() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(crate::SAVED_FILE), UNKNOWN).unwrap();
        let saved = start_with(dir.path(), "radarr:\n  url: http://file\n  typo: 4\n").unwrap();
        let view = saved.view().unwrap();
        let keys: Vec<&str> = view.unknown.keys().map(String::as_str).collect();
        assert_eq!(
            keys,
            [
                "gone_section",
                "radarr.limit.old",
                "radarr.renamed_key",
                "radarr.typo"
            ]
        );
        assert!(view.unknown["gone_section"].starts_with("saved "));
        assert_eq!(view.unknown["radarr.typo"], "file s.yaml");
        assert!(
            !view.origins.contains_key("radarr.renamed_key"),
            "{:?}",
            view.origins
        );
        assert_eq!(view.values["radarr"]["url"], "http://file");
        assert_eq!(view.values["radarr"]["limit"]["per_minute"], 60);
        assert!(view.values.get("gone_section").is_none());
        assert_eq!(saved_text(dir.path()), UNKNOWN, "the file is untouched");
    }

    #[test]
    fn a_known_key_of_the_wrong_type_still_refuses_to_start() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join(crate::SAVED_FILE),
            "gone_section: 1\nradarr:\n  workers: many\n",
        )
        .unwrap();
        let Err(error) = start_with(dir.path(), FILE) else {
            panic!("started");
        };
        let message = error.to_string();
        assert!(
            message.starts_with("radarr.workers (from saved "),
            "{message}"
        );
    }

    #[test]
    fn a_save_keeps_unknown_keys_and_a_reset_removes_a_saved_one() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(crate::SAVED_FILE), UNKNOWN).unwrap();
        let saved = start_with(dir.path(), "radarr:\n  typo: 4\n").unwrap();
        let restart = saved.restart();
        save(&saved, json!({"radarr.workers": 5}), &[]).unwrap();
        let text = saved_text(dir.path());
        for kept in ["gone_section:", "renamed_key: 2", "old: 3", "workers: 5"] {
            assert!(text.contains(kept), "{kept} in {text}");
        }

        let errors = save(&saved, json!({}), &["radarr.typo"]).unwrap_err();
        assert_eq!(fields_with_errors(errors), ["radarr.typo"]);
        let errors = save(&saved, json!({"gone_section": 1}), &[]).unwrap_err();
        assert_eq!(fields_with_errors(errors), ["gone_section"]);

        save(&saved, json!({}), &["gone_section", "radarr.limit.old"]).unwrap();
        let text = saved_text(dir.path());
        assert!(!text.contains("gone_section"), "{text}");
        assert!(!text.contains("old:"), "{text}");
        assert!(text.contains("renamed_key: 2"), "{text}");
        let keys: Vec<String> = saved.view().unwrap().unknown.into_keys().collect();
        assert_eq!(keys, ["radarr.renamed_key", "radarr.typo"]);
        drop(restart);
    }
}
