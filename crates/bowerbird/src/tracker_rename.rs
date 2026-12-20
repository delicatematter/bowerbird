//! #1217 renamed the Config kind `indexer` to `tracker`, its Secrets to `tracker.<id>.…` and the
//! settings section `indexers` to `trackers`, moved `indexer_script` items to the Adapters'
//! folder, and moved the `downloads` seeding settings onto each Tracker. A start rewrites an older state before Secrets, settings and Config open it.
//! Each step is safe to run again, so the next start finishes a crashed one.

use std::fs;
use std::io;
use std::path::Path;

use anyhow::Context as _;
use bowerbird_core::{ConfigKind, SeedingRule, Span, confined};
use bowerbird_indexers::{Adapter, Tracker};
use serde_json::{Map, Value};

use crate::folders::Folders;

const OLD: &str = "indexer";

/// What a start rewrote: logged once logging is up.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Renamed {
    secrets: usize,
    trackers: usize,
    adapters: usize,
    settings: bool,
    seeding: usize,
}

impl Renamed {
    pub(crate) fn log(&self) {
        if *self != Self::default() {
            tracing::info!(
                secrets = self.secrets,
                trackers = self.trackers,
                adapters = self.adapters,
                settings = self.settings,
                seeding = self.seeding,
                "Indexers renamed to Trackers"
            );
        }
    }
}

/// Blocks on file I/O.
pub(crate) fn run(folders: &Folders) -> anyhow::Result<Renamed> {
    let config = folders.state.join("config");
    let mut renamed = Renamed {
        secrets: rename_secrets(&folders.secrets)?,
        trackers: bowerbird_settings::config::move_before_load::<Tracker>(
            &config, "indexers", tracker,
        )?
        .len(),
        adapters: bowerbird_settings::config::move_before_load::<Adapter>(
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
        seeding: 0,
    };
    // After the move: it writes into `config/trackers/`.
    renamed.seeding = move_seeding(&folders.state, &config)?;
    Ok(renamed)
}

const SEEDING_KEYS: [&str; 3] = ["after_placing", "remove_at_ratio", "remove_after_days"];

/// The three `downloads` seeding settings become the `seeding` of each Tracker that has
/// none, then go. Each Tracker is written before the keys go, so a crash between leaves the
/// next start to finish. The Trackers written.
fn move_seeding(state: &Path, config: &Path) -> anyhow::Result<usize> {
    let held = bowerbird_settings::keys_before_load(state, "downloads", &SEEDING_KEYS)?;
    if held.is_empty() {
        return Ok(0);
    }
    let mut written = 0;
    if let Some(rule) = seeding_said(&held)? {
        let rule = serde_json::to_value(rule)?;
        let rewrite = |item: &Value| {
            let mut item = item.as_object()?.clone();
            if item.contains_key("seeding") {
                return None;
            }
            item.insert("seeding".to_owned(), rule.clone());
            Some(Value::Object(item))
        };
        written =
            bowerbird_settings::config::rewrite_each_before_load::<Tracker>(config, rewrite)?.len();
    }
    bowerbird_settings::remove_keys_before_load(state, "downloads", &SEEDING_KEYS)?;
    Ok(written)
}

/// The rule that removes a placed download as the settings did; `None` keeps it, Unmanaged.
/// `remove` took one at once whatever its ratio or days said, which `seed_time: 0s` does
/// now, as a Managed rule needs a condition.
fn seeding_said(held: &Map<String, Value>) -> anyhow::Result<Option<SeedingRule>> {
    let positive = |key: &str| -> anyhow::Result<Option<f64>> {
        match held.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(value) => match value.as_f64() {
                Some(number) if number.is_finite() && number > 0.0 => Ok(Some(number)),
                _ => anyhow::bail!("downloads.{key} in settings.yaml must be a number above 0"),
            },
        }
    };
    let ratio = positive("remove_at_ratio")?;
    let days = positive("remove_after_days")?;
    let managed = |ratio, seed_time| SeedingRule {
        managed: true,
        ratio,
        seed_time,
        ..SeedingRule::UNMANAGED
    };
    match held.get("after_placing").and_then(Value::as_str) {
        Some("remove") => return Ok(Some(managed(None, Some(Span::ZERO)))),
        None | Some("keep") => {}
        Some(other) => {
            anyhow::bail!("downloads.after_placing in settings.yaml is {other}: keep or remove")
        }
    }
    // Whole seconds: `1.5` days is `1d12h`.
    let seed_time = days.map(|days| Span::from_seconds((days * 86_400.0).round() as u64));
    Ok((ratio.is_some() || seed_time.is_some()).then(|| managed(ratio, seed_time)))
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

/// A Tracker's `site.access` naming its Secrets under their new names; `None` when it names
/// none under the old.
fn tracker(id: &str, item: &Value) -> Option<Value> {
    let old = format!("{OLD}.{id}.");
    let mut item = item.clone();
    let mut changed = false;
    let access = item.get_mut("site")?.get_mut("access")?;
    for name in access.as_object_mut()?.values_mut() {
        if let Some(rest) = name.as_str().and_then(|name| name.strip_prefix(&old)) {
            *name = Value::String(format!("{}.{id}.{rest}", Tracker::KEY));
            changed = true;
        }
    }
    changed.then_some(item)
}
