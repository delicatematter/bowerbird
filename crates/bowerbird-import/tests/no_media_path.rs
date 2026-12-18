//! An Import makes Wants, so it is refused while the Library has no Media path (#2496).
#![allow(clippy::unwrap_used, reason = "tests")]

use std::collections::BTreeMap;
use std::sync::Arc;

use bowerbird_core::{ErrorKind, EventBus};
use bowerbird_http::HttpClient;
use bowerbird_import::{ImportInput, Importer};
use bowerbird_library::LibraryConfig;

// Mutation: `refuse_with_no_media_path` dropped runs the import (its error is the
// unreachable address), so `unwrap_err` panics.
#[tokio::test]
async fn an_import_is_refused_while_no_media_path_exists() {
    let dir = tempfile::tempdir().unwrap();
    let store = bowerbird_wants::testing::store(dir.path());
    let libraries = tokio::sync::watch::channel(Arc::new(BTreeMap::new())).1;
    let importer = Importer::new(
        &HttpClient::new().unwrap(),
        &store,
        &EventBus::default(),
        &bowerbird_rules::Profiles::builtin(),
        &LibraryConfig::new(libraries),
    );
    // Never dialed: the refusal comes first.
    let input: ImportInput = serde_json::from_value(serde_json::json!({
        "radarr_url": "http://127.0.0.1:9/radarr",
        "radarr_api_key": "hand-written",
    }))
    .unwrap();

    let refused = importer.run(input).await.unwrap_err();

    assert_eq!(refused.kind, ErrorKind::Conflict);
    assert_eq!(
        refused.message,
        "the Library has no Media path: add one in Settings > Storage"
    );
}
