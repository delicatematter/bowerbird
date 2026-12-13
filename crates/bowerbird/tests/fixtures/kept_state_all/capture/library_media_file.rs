//! `bowerbird-library` at bfe6efea, in `media_file.rs`: media files, Root probes and an
//! ignored path.

use std::path::{Path, PathBuf};

use bowerbird_core::id::RootId;
use bowerbird_core::plugin::{Fallback, PlacementMethod, StorageProbe, Unchecked};
use bowerbird_core::{Audio, Codec, Hdr, Modifier, Quality, Resolution, Revision, Source};
use bowerbird_store::{Store, Tables};

use super::{Joined, LibraryPath, MediaFile, write};
use crate::root_storage;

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

const AT: &str = "2026-12-13T05:00:00Z";

#[tokio::test]
#[ignore = "capture only: capture.sh"]
async fn capture_kept_state_all() {
    let path = PathBuf::from(std::env::var("KEPT_STATE_ALL").unwrap());
    Store::new(path, AREAS)
        .call(|connection| {
            let full = Quality {
                source: Some(Source::BluRay),
                resolution: Some(Resolution::P2160),
                modifier: Some(Modifier::Remux),
                codec: Some(Codec::H265),
                hdr: Some(Hdr::DolbyVision),
                audio: Some(Audio::TrueHd),
                size: Some(40_000_000_000),
            };
            let bare = Quality {
                source: None,
                resolution: None,
                modifier: None,
                codec: None,
                hdr: None,
                audio: None,
                size: None,
            };
            // The live file of an upgrade, and the piece it replaced.
            write(
                connection,
                &MediaFile {
                    id: "media_file_KeptStateAll00001".parse().unwrap(),
                    part_id: "part_KeptStateAll00001".parse().unwrap(),
                    root_id: RootId::new("movies"),
                    path: LibraryPath::new("Kept Film Full (2020)/Kept.Film.Full.2020.mkv"),
                    bytes: 40_000_000_000,
                    quality: full,
                    revision: Revision {
                        version: 2,
                        repack: true,
                    },
                    unchecked: None,
                    added_at: AT.into(),
                    replaced_by: None,
                    gone_at: None,
                    piece: None,
                    joined: None,
                },
            )?;
            write(
                connection,
                &MediaFile {
                    id: "media_file_KeptStateAll00002".parse().unwrap(),
                    part_id: "part_KeptStateAll00001".parse().unwrap(),
                    root_id: RootId::new("movies"),
                    path: LibraryPath::new("Kept Film Full (2020)/Kept.Film.Full.2020.cd1.iso"),
                    bytes: 4_000_000_000,
                    quality: bare,
                    revision: Revision::default(),
                    unchecked: Some(Unchecked::Disc),
                    added_at: AT.into(),
                    replaced_by: Some("media_file_KeptStateAll00001".parse().unwrap()),
                    gone_at: Some(AT.into()),
                    piece: Some(1),
                    joined: Some(Joined::Disc),
                },
            )?;
            write(
                connection,
                &MediaFile {
                    id: "media_file_KeptStateAll00003".parse().unwrap(),
                    part_id: "part_KeptStateAll00002".parse().unwrap(),
                    root_id: RootId::new("series"),
                    path: LibraryPath::new("Kept Show/Season 01/Kept.Show.S01E01.720p.mkv"),
                    bytes: 1_000_000_000,
                    quality: Quality {
                        resolution: Some(Resolution::P720),
                        ..bare
                    },
                    revision: Revision::default(),
                    unchecked: Some(Unchecked::Container),
                    added_at: AT.into(),
                    replaced_by: None,
                    gone_at: Some(AT.into()),
                    piece: Some(2),
                    joined: Some(Joined::Length),
                },
            )?;
            root_storage::record(
                connection,
                &RootId::new("movies"),
                Path::new("/tmp/bowerbird-kept-state/library/movies"),
                &Ok(StorageProbe {
                    filesystem: "zfs".into(),
                    methods: vec![PlacementMethod::BlockShare, PlacementMethod::Hardlink],
                    fell_back: vec![Fallback {
                        method: PlacementMethod::Reflink,
                        error: "Operation not supported".into(),
                    }],
                    read_only: false,
                }),
            )?;
            root_storage::record(
                connection,
                &RootId::new("series"),
                Path::new("/tmp/bowerbird-kept-state/library/series"),
                &Err("Permission denied".into()),
            )?;
            // library_ignore's own statement: the operation needs a Library in Config.
            connection.execute(
                "INSERT OR IGNORE INTO library_ignored (root_id, path) VALUES (?1, ?2)",
                ("movies", "extras"),
            )?;
            Ok(())
        })
        .await
        .unwrap();
}
