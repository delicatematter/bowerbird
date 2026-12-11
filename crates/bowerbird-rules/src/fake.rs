//! Test fixtures for crates that register `want_add`.

use std::collections::BTreeMap;
use std::sync::Arc;

use bowerbird_core::id::LibraryId;
use bowerbird_core::{Kind, KindReceiver, Library};
use bowerbird_script::ScriptHost;

use crate::Profiles;

/// The built-in Profiles (`1080p` among them) and a Library per id, each at `/<id>`.
pub fn want_add_choices(library_ids: &[&str]) -> (Profiles, KindReceiver<Library>) {
    let scripts = Arc::new(ScriptHost::new(Default::default()));
    let (_, profiles) = tokio::sync::watch::channel(Arc::new(BTreeMap::new()));
    let libraries = library_ids.iter().map(|id| {
        let library = Library {
            path: format!("/{id}").into(),
            kinds: Kind::ALL.to_vec(),
            naming: Default::default(),
            storage: Default::default(),
            max_gone_percent: 10,
        };
        (LibraryId::new(*id), library)
    });
    let (_, libraries) = tokio::sync::watch::channel(Arc::new(libraries.collect()));
    (Profiles::new(profiles, &scripts), libraries)
}
