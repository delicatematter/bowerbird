//! An Import makes Wants, so it is refused while the Library has no Media path.
#![allow(clippy::unwrap_used, reason = "tests")]

use std::collections::BTreeMap;
use std::sync::Arc;

use bowerbird_compare::import::{ImportInput, Importer};
use bowerbird_core::{ErrorKind, EventBus};
use bowerbird_http::HttpClient;
use bowerbird_library::LibraryConfig;

#[tokio::test]
async fn an_import_is_refused_while_no_media_path_exists() {
    let dir = tempfile::tempdir().unwrap();
    let store = bowerbird_wants::testing::store(dir.path());
    let libraries = tokio::sync::watch::channel(Arc::new(BTreeMap::new())).1;
    let importer = Importer::new(
        &HttpClient::new().unwrap(),
        &store,
        &EventBus::default(),
        &bowerbird_profiles::Profiles::shipped(),
        &LibraryConfig::new(libraries),
        std::sync::Arc::new(bowerbird_core::fake::FakeContainerReader),
    );
    // Never dialed: the refusal comes first.
    let input: ImportInput = serde_json::from_value(serde_json::json!({
        "radarr_url": "http://127.0.0.1:9/radarr",
        "radarr_api_key": "hand-written",
    }))
    .unwrap();

    let refused = importer.run(input).await.unwrap_err();

    assert_eq!(refused.kind, ErrorKind::Conflict);
}
