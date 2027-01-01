//! A section as `serve` claims it, and saves through [`SavedSettings`] as `settings_save`
//! makes them, for other crates' tests.
#![allow(clippy::expect_used, reason = "test setup")]

use std::collections::BTreeMap;
use std::path::Path;

use bowerbird_core::EventBus;
use bowerbird_core::store::Store;
use serde_json::{Map, Value, json};
use tempfile::TempDir;

use crate::config::{Config, ConfigFiles, KindFile};
use crate::settings::read_sections;
use crate::{Live, SETTINGS_FILE, SavedSettings, Settings, SettingsSection};

/// The config files of the state folder `state`, when a test needs only the settings.
pub fn settings_files(state: &Path) -> ConfigFiles {
    let settings = KindFile::settings(&[], json!({}));
    ConfigFiles::new(state.join("config"), vec![settings])
}

/// The config files of the state folder `state` with the settings and `kinds`, each written as a
/// new install has it where it is missing.
pub fn config_files(state: &Path, kinds: impl IntoIterator<Item = KindFile>) -> ConfigFiles {
    let settings = KindFile::settings(&[], json!({}));
    let kinds = [settings].into_iter().chain(kinds).collect();
    let files = ConfigFiles::new(state.join("config"), kinds);
    files.write_missing().expect("written");
    files
}

/// The Config of no file, for operations a test calls nothing of it through.
pub fn no_config(store: &Store) -> Config {
    let (_dir, secrets) = bowerbird_secrets::testing::secrets();
    Config::new(no_files(), store.clone(), EventBus::default(), secrets)
}

pub fn no_files() -> ConfigFiles {
    ConfigFiles::new(std::path::PathBuf::new(), Vec::new())
}

/// The config folders that tests of the patches start from, as `<release>/<sample>/`: whole, in the
/// format of that release, and never edited once it is out.
pub fn sample_releases() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/config")
}

/// A sample in today's format.
pub fn sample(name: &str) -> std::path::PathBuf {
    sample_releases().join("0.32.0").join(name)
}

/// The items of `<file>.yaml` in [`sample`] `name`.
#[cfg(test)]
pub(crate) fn sample_items(name: &str, file: &str) -> Map<String, Value> {
    let text = std::fs::read_to_string(sample(name).join(format!("{file}.yaml"))).expect("text");
    let mut top = crate::settings::read_yaml(&text).expect("YAML");
    let items = top[file].as_object_mut().expect("items by id");
    std::mem::take(items)
}

/// Writes `item`, YAML, as `id` in `config/<file>.yaml` of the state folder `state`, beside those
/// there.
pub fn write_item(state: &Path, file: &str, id: &str, item: &str) {
    let item = crate::settings::read_yaml(item).expect("YAML");
    edit_items(state, file, |items| {
        items.insert(id.to_owned(), item);
    });
}

pub fn remove_item(state: &Path, file: &str, id: &str) {
    edit_items(state, file, |items| {
        items.remove(id);
    });
}

/// Item `id` as `config/<file>.yaml` of the state folder `state` has it.
pub fn read_item(state: &Path, file: &str, id: &str) -> Option<Value> {
    let mut found = None;
    edit_items(state, file, |items| found = items.get(id).cloned());
    found
}

fn edit_items(state: &Path, file: &str, edit: impl FnOnce(&mut Map<String, Value>)) {
    let path = state.join("config").join(format!("{file}.yaml"));
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    let before = crate::settings::read_yaml(&text).expect("YAML");
    let mut top = before.as_object().cloned().unwrap_or_default();
    top.entry("version").or_insert(json!(1));
    // The Library is its file's one item, under its id.
    if file == "library" {
        edit(&mut top);
    } else {
        let items = top.entry(file).or_insert(json!({}));
        if items.is_null() {
            *items = json!({});
        }
        edit(items.as_object_mut().expect("items by id"));
    }
    let after = Value::Object(top);
    if after != before {
        std::fs::create_dir_all(state.join("config")).expect("the config folder");
        let text = serde_saphyr::to_string(&after).expect("YAML");
        std::fs::write(path, text).expect("written");
    }
}

/// Writes `sections`, YAML or JSON, as the settings of the state folder `state`.
pub fn write_settings(state: &Path, sections: &str) {
    let file = state.join(SETTINGS_FILE);
    std::fs::create_dir_all(state.join("config")).expect("the config folder");
    std::fs::write(file, format!("version: 1\n{sections}")).expect("written");
}

/// `S` started from a `settings.yaml` holding `value`, with no environment. Keep the
/// `TempDir`: a save writes the file in it.
pub fn started<S: SettingsSection>(value: &S) -> (TempDir, SavedSettings, Live<S>) {
    let dir = tempfile::tempdir().expect("a temporary folder");
    let sections = serde_saphyr::to_string(&json!({ S::KEY: value })).expect("YAML");
    write_settings(dir.path(), &sections);
    let (saved, live) = restarted(dir.path());
    (dir, saved, live)
}

/// `S` as a start in the state folder `state` reads it, with no environment.
pub fn restarted<S: SettingsSection>(state: &Path) -> (SavedSettings, Live<S>) {
    let files = settings_files(state);
    let sections = read_sections(&files).expect("the file");
    let mut settings = Settings::from_sources(&files, sections, []);
    let live = settings.section::<S>();
    (SavedSettings::new(settings.finish()), live)
}

/// Saves `values`, an object of dotted keys, as one `settings_save`; panics on a refusal, with
/// its errors, and when the save would restart `serve`.
pub fn save(saved: &SavedSettings, values: Value) {
    let set: BTreeMap<String, Value> = serde_json::from_value(values).expect("dotted keys");
    let keys: Vec<String> = set.keys().cloned().collect();
    let prepared = saved.prepare(set, Vec::new()).expect("a valid save");
    saved.commit(prepared).expect("written");
    assert!(
        saved.restart().borrow().is_none(),
        "{keys:?} restarts serve: on a RESTART or PINNED list"
    );
}
