//! A section as `serve` claims it, and saves through [`SavedSettings`] as `settings_save`
//! makes them, for other crates' tests.
#![allow(clippy::expect_used, reason = "test setup")]

use std::collections::BTreeMap;

use serde_json::{Value, json};
use tempfile::TempDir;

use crate::{Live, SETTINGS_FILE, SavedSettings, Settings, SettingsSection};

/// `S` started from a `settings.yaml` holding `value`, with no environment. Keep the
/// `TempDir`: a save writes the file in it.
pub fn started<S: SettingsSection>(value: &S) -> (TempDir, SavedSettings, Live<S>) {
    let dir = tempfile::tempdir().expect("a temporary folder");
    // JSON is YAML.
    let file = json!({ S::KEY: value }).to_string();
    std::fs::write(dir.path().join(SETTINGS_FILE), &file).expect("written");
    let mut settings = Settings::from_sources(dir.path(), Some(&file), []).expect("the file");
    let live = settings.section::<S>().expect("the section");
    let saved = SavedSettings::new(settings.finish().expect("the start"));
    (dir, saved, live)
}

/// Saves the dotted `key`; panics on a refusal, with its errors.
pub fn save(saved: &SavedSettings, key: &str, value: Value) {
    let set = BTreeMap::from([(key.to_owned(), value)]);
    let prepared = saved.prepare(set, Vec::new()).expect("a valid save");
    saved.commit(prepared).expect("written");
    assert!(
        saved.restart().borrow().is_none(),
        "{key} restarts serve: it is on a RESTART or LOCKED list"
    );
}
