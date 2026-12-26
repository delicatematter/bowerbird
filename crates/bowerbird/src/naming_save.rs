//! Refuses a saved name rule whose absolute number a scan does not read. Not in the settings' own
//! check, which also runs at a start: there a change to the Parser would refuse an older file.

use std::sync::Arc;

use bowerbird_library::NamingSettings;
use bowerbird_settings::SettingsSection as _;
use bowerbird_settings::config::{Joint, JointCheck, JointSave, SaveFieldError};
use serde_json::{Map, Value};

pub(crate) fn joint_check() -> JointCheck {
    Arc::new(|save: JointSave| {
        Box::pin(async move {
            let refused = (naming_in(&save.after).unread_absolutes(&naming_in(&save.before)))
                .into_iter()
                .map(|error| SaveFieldError::new(None, None, error.field, error.message))
                .collect();
            Ok(Joint {
                refused,
                ..Joint::default()
            })
        })
    })
}

fn naming_in(settings: &Map<String, Value>) -> NamingSettings {
    (settings.get(NamingSettings::KEY))
        .and_then(|section| serde_json::from_value(section.clone()).ok())
        .unwrap_or_default()
}
