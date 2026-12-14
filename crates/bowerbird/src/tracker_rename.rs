//! #1217 renamed the Config kinds `indexer` and `indexer_script` to `tracker` and
//! `tracker_script`, their Secrets to `tracker.<id>.…` and the settings section `indexers` to
//! `trackers`. A start rewrites an older state before Secrets, settings and Config open it.
//! Each step is safe to run again, so the next start finishes a crashed one.

use std::fs;
use std::io;
use std::path::Path;

use anyhow::Context as _;
use bowerbird_core::{ConfigKind, confined};
use bowerbird_indexers::{Tracker, TrackerScript};
use serde_json::Value;

use crate::folders::Folders;

const OLD: &str = "indexer";

/// What a start rewrote: logged once logging is up.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Renamed {
    secrets: usize,
    trackers: usize,
    scripts: usize,
    settings: bool,
}

impl Renamed {
    pub(crate) fn log(&self) {
        if *self != Self::default() {
            tracing::info!(
                secrets = self.secrets,
                trackers = self.trackers,
                scripts = self.scripts,
                settings = self.settings,
                "Indexers renamed to Trackers"
            );
        }
    }
}

/// Blocks on file I/O.
pub(crate) fn run(folders: &Folders) -> anyhow::Result<Renamed> {
    let config = folders.state.join("config");
    Ok(Renamed {
        secrets: rename_secrets(&folders.secrets)?,
        trackers: bowerbird_config::move_before_load::<Tracker>(&config, "indexers", tracker)?
            .len(),
        scripts: bowerbird_config::move_before_load::<TrackerScript>(
            &config,
            "indexer_scripts",
            |_, _| None,
        )?
        .len(),
        settings: bowerbird_settings::rename_section_before_load(
            &folders.state,
            "indexers",
            "trackers",
        )?,
    })
}

/// `indexer.<rest>.age` to `tracker.<rest>.age`, whether or not a Tracker names it. An old
/// and a new file of one name stop the start.
fn rename_secrets(folder: &Path) -> anyhow::Result<usize> {
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(0),
        Err(error) => return Err(error).context(folder.display().to_string()),
    };
    let mut renamed = 0;
    for entry in entries {
        let old = entry?.path();
        let Some(rest) = (old.file_name().and_then(|name| name.to_str()))
            .and_then(|name| name.strip_prefix(&format!("{OLD}.")))
            .filter(|rest| rest.ends_with(".age"))
        else {
            continue;
        };
        let new = folder.join(format!("{}.{rest}", Tracker::KEY));
        match fs::symlink_metadata(&new) {
            Ok(_) => anyhow::bail!(
                "{} and {} both exist: keep one",
                old.display(),
                new.display()
            ),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                confined::rename(folder, &old, &new)?;
            }
            Err(error) => return Err(error).context(new.display().to_string()),
        }
        renamed += 1;
    }
    Ok(renamed)
}

/// A Tracker's `access` naming its Secrets under their new names; `None` when it names none
/// under the old.
fn tracker(id: &str, item: &Value) -> Option<Value> {
    let old = format!("{OLD}.{id}.");
    let mut item = item.clone();
    let mut changed = false;
    for name in item.get_mut("access")?.as_object_mut()?.values_mut() {
        if let Some(rest) = name.as_str().and_then(|name| name.strip_prefix(&old)) {
            *name = Value::String(format!("{}.{id}.{rest}", Tracker::KEY));
            changed = true;
        }
    }
    changed.then_some(item)
}
