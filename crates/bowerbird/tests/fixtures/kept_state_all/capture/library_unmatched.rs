//! `bowerbird-library` at bfe6efea, in `library_scan.rs`: unmatched paths.

use std::path::PathBuf;

use bowerbird_core::id::RootId;
use bowerbird_store::{Store, Tables};

use super::{RootUnmatched, write_unmatched};
use crate::{LibraryPath, Unmatchable};

macro_rules! area {
    ($area:literal) => {
        Tables {
            area: $area,
            sql: include_str!(concat!("../../bowerbird-", $area, "/tables.sql")),
        }
    };
}

const AREAS: &[Tables] = &[
    area!("events"),
    area!("auth"),
    area!("engine"),
    area!("library"),
    area!("schedules"),
    area!("onboarding"),
    area!("indexers"),
];

#[tokio::test]
#[ignore = "capture only: capture.sh"]
async fn capture_kept_state_all() {
    let path = PathBuf::from(std::env::var("KEPT_STATE_ALL").unwrap());
    Store::new(path, AREAS)
        .call(|connection| {
            for (root, path, reason) in [
                ("movies", "Untitled/video.mkv", Unmatchable::NoTitle),
                ("series", "Kept Show/Season 01/extra.mkv", Unmatchable::NoEpisode),
            ] {
                write_unmatched(
                    connection,
                    &RootUnmatched {
                        root_id: RootId::new(root),
                        path: LibraryPath::new(path),
                        reason,
                    },
                )?;
            }
            Ok(())
        })
        .await
        .unwrap();
}
