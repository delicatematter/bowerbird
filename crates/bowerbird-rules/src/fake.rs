//! Test fixtures for crates that register `want_add`.

use std::collections::BTreeMap;
use std::sync::Arc;

use bowerbird_script::ScriptHost;

use crate::Profiles;

/// The built-in Profiles, `1080p` among them.
pub fn want_add_profiles() -> Profiles {
    let scripts = Arc::new(ScriptHost::new(Default::default()));
    let (_, profiles) = tokio::sync::watch::channel(Arc::new(BTreeMap::new()));
    Profiles::new(profiles, &scripts)
}
