//! `bowerbird-library` at 4ae39ba5, a child of `scan_refusal.rs`: the `standup` Media path's
//! scan refused, as a scan of a folder that is not there keeps it.

use std::path::{Path, PathBuf};

use bowerbird_core::id::MediaPathId;
use bowerbird_core::store::Store;

use super::{ScanRefusal, ScanRefusalCause, refused};

#[tokio::test]
#[ignore = "capture only: capture.sh"]
async fn capture_kept_state() {
    let path = PathBuf::from(std::env::var("KEPT_STATE_DB").unwrap());
    Store::open(path, AREAS)
        .unwrap()
        .call(|connection| {
            refused(
                connection,
                &MediaPathId::new("standup"),
                Path::new("/tmp/bowerbird-kept-state/library/standup"),
                &ScanRefusal::new(
                    ScanRefusalCause::Missing,
                    "the folder is not there".into(),
                    "mount it, or change the Media path",
                ),
            )
        })
        .await
        .unwrap();
}

include!("kept_state_areas.rs");
