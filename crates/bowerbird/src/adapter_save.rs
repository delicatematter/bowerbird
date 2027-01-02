//! A save of an `adapter`, or one that turns a Tracker on over an Adapter, runs
//! `adapter_check`; `Trackers::check_save` holds the rule. One by a Token that lets a Tracker
//! reach a new host gives that Tracker's Secrets again (BEHAVIORS 9.7).

use std::collections::BTreeMap;
use std::sync::Arc;

use bowerbird_config::config::{
    Config, ConfigError, ItemNote, Joint, JointCheck, JointSave, SaveFieldError, SaveNote,
};
use bowerbird_core::id::{AdapterId, ConfigItemId, TrackerId};
use bowerbird_core::{Caller, ConfigKind, ErrorKind, OperationError};
use bowerbird_trackers::{Adapter, SaveChecked, SavedReach, Tracker, Trackers};
use serde_json::Value;

const REACHES_FURTHER: &str = "its adapter reaches a new host: give this tracker's secrets again";

pub(crate) fn joint_check(config: Config, trackers: Arc<Trackers>) -> JointCheck {
    Arc::new(move |save: JointSave| {
        let (config, trackers) = (config.clone(), Arc::clone(&trackers));
        Box::pin(async move {
            let mut adapters = Vec::new();
            let mut changed = BTreeMap::new();
            for change in save.changes {
                // An item that does not parse is refused by its kind's own check.
                if change.kind == Adapter::KEY {
                    let Some(Ok(adapter)) = change.item.map(serde_json::from_value::<Adapter>)
                    else {
                        continue;
                    };
                    adapters.push((AdapterId::from(change.id), adapter));
                } else if change.kind == Tracker::KEY {
                    let tracker = (change.item).and_then(|item| serde_json::from_value(item).ok());
                    changed.insert(TrackerId::from(change.id), tracker);
                }
            }
            let mut joint = Joint::default();
            if matches!(save.caller, Caller::Token { .. })
                && !(adapters.is_empty() && changed.is_empty())
            {
                let saved = bowerbird_core::blocking(move || saved_reach(&config)).await??;
                let given = |name: &_| save.secrets.contains_key(name);
                for (id, field) in trackers.reaching_further(&saved, &adapters, &changed, given) {
                    joint.refused.push(SaveFieldError::new(
                        Some(Tracker::KEY.to_owned()),
                        Some(ConfigItemId::from(id)),
                        field,
                        REACHES_FURTHER,
                    ));
                }
            }
            for checked in trackers.check_save(adapters, changed).await? {
                let SaveChecked {
                    id,
                    tracker,
                    problems,
                    total,
                    refused,
                    hosts_added,
                } = checked;
                let (kind, id, field) = match tracker {
                    Some(tracker) => (Tracker::KEY, ConfigItemId::from(tracker), "adapter"),
                    None => (Adapter::KEY, ConfigItemId::from(id), ""),
                };
                let kind = kind.to_owned();
                let message = problems
                    .first()
                    .map(|first| match total {
                        1 => format!("{}: {}", first.at, first.message),
                        total => format!("{}: {}, and {} more", first.at, first.message, total - 1),
                    })
                    .unwrap_or_default();
                let problems = (problems.iter())
                    .map(serde_json::to_value)
                    .collect::<Result<Vec<Value>, _>>()
                    .map_err(|error| OperationError::new(ErrorKind::Internal, error.to_string()))?;
                if refused {
                    joint.refused.push(SaveFieldError {
                        problems,
                        ..SaveFieldError::new(Some(kind), Some(id), field, message)
                    });
                } else {
                    let note = SaveNote {
                        hosts_added,
                        problems,
                        ..SaveNote::default()
                    };
                    joint.notes.push(ItemNote { kind, id, note });
                }
            }
            Ok(joint)
        })
    })
}

/// Blocks on file I/O.
fn saved_reach(config: &Config) -> Result<SavedReach, ConfigError> {
    let trackers = config.written_on_disk::<Tracker>()?.into_iter();
    Ok(SavedReach {
        adapters: config.on_disk()?,
        trackers: trackers
            .map(|(id, item)| (id, Tracker::reach(&item)))
            .collect(),
    })
}
