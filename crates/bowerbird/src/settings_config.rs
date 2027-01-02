//! `settings.yaml`. The crate that uses a section describes it, in its `SettingsSection`, and
//! `main.rs` claims it. A release changes the whole file by one list of patches.

use serde_json::{Value, json};

/// What a new install has in it.
pub(crate) fn new_install() -> Value {
    json!({"server": {"mode": "shadow"}})
}
