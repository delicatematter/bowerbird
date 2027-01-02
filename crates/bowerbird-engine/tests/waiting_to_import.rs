//! A film or show that waits on the Import tab is used when somebody asks for it (BEHAVIORS.md
//! 8.8): what it has on disk is not downloaded.
#![allow(
    clippy::disallowed_methods,
    reason = "tests write the files of their media path"
)]

use std::sync::Arc;

use bowerbird_core::fake::{FakeFeed, FakeMetadataSource};
use bowerbird_core::plugin::{PartMetadata, ReleaseDates, ShowStatus, TitleMetadata};
use bowerbird_core::{ExternalIds, Kind};
use serde_json::{Value, json};

use crate::common::{self, Answering, Rig, World, hd, show, unsized_release};

fn film(name: &str, year: u16, tmdb_id: u64) -> TitleMetadata {
    TitleMetadata {
        ids: ExternalIds {
            tmdb_id: Some(tmdb_id),
            ..ExternalIds::default()
        },
        parts: vec![PartMetadata {
            release_dates: ReleaseDates {
                digital: Some(format!("{year}-06-01")),
                ..ReleaseDates::default()
            },
            ..PartMetadata::default()
        }],
        ..TitleMetadata::new(Kind::Film, name, Some(year))
    }
}

/// The Tracker has everything asked for. Of two films with one name only the other year waits, and
/// of the show season 1 is asked for, which lacks an episode on disk.
#[tokio::test(start_paused = true)]
async fn what_waits_to_be_imported_is_used_once_asked_for() {
    const FILES: [&str; 4] = [
        "Moss Lane (2024)/Season 01/Moss Lane - S01E01 [WEBDL-1080p].mkv",
        "Moss Lane (2024)/Season 02/Moss Lane - S02E01 [WEBDL-1080p].mkv",
        "Quillmere (2019)/Quillmere (2019) [WEBDL-1080p].mkv",
        "Tarnbrook (2020)/Tarnbrook (2020) [WEBDL-1080p].mkv",
    ];
    const OFFERED: [&str; 5] = [
        "Moss.Lane.S01E01.1080p.WEB-DL-X",
        "Moss.Lane.S01E02.1080p.WEB-DL-X",
        "Moss.Lane.S02E01.1080p.WEB-DL-X",
        "Quillmere.2019.1080p.WEB-DL-X",
        "Tarnbrook.2011.1080p.WEB-DL-X",
    ];
    let aired = "2024-03-01";
    let episodes = [(1, 1, aired), (1, 2, aired), (2, 1, aired)];
    let titles = vec![
        film("Quillmere", 2019, 8),
        film("Tarnbrook", 2011, 9),
        show("Moss Lane", 7, ShowStatus::Ended, &episodes),
    ];
    let feed = Answering::over(FakeFeed::new(false), |_| {
        Box::pin(async { Ok(OFFERED.map(unsized_release).to_vec()) })
    });
    let rig = Rig::with(World::new(), hd(), |plugins| {
        plugins.metadata_source = Arc::new(FakeMetadataSource { titles });
        plugins.indexers = common::indexers(vec![("tracker", feed.clone())]);
    });
    for file in FILES {
        let path = rig.path("films").join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, file).unwrap();
    }
    let scan = rig.engine.library_scan();
    scan.scan(Default::default()).await.unwrap();
    assert!(rig.live().await.is_empty(), "nothing is asked for yet");
    let warned = async || -> usize {
        let kind = bowerbird_core::WarningKind::NotImported;
        let open = rig.open_warnings(kind).await;
        open.iter().map(|warning| warning.paths.len()).sum()
    };
    assert_eq!(warned().await, 3);

    let ask = async |kind: &str, name: &str, year: u16, tmdb_id: u64, seasons: Value| {
        let mut asked = json!({"kind": kind, "name": name, "year": year, "profile_id": "hd",
                               "ids": {"tmdb_id": tmdb_id}});
        if kind == "show" {
            asked["scope"] = json!({"selection": {"seasons": seasons},
                                    "future": false});
        }
        rig.call("title_create", asked).await
    };
    ask("film", "Quillmere", 2019, 8, Value::Null).await;
    ask("film", "Tarnbrook", 2011, 9, Value::Null).await;
    ask("show", "Moss Lane", 2024, 7, json!([1])).await;
    rig.pace(common::now()).await;
    rig.tick().await;

    let mut taken = rig.taken();
    taken.sort();
    assert_eq!(taken, [OFFERED[1], OFFERED[4]], "only what is not on disk");
    let live = rig.live().await;
    for (file, used) in FILES.iter().zip([true, true, true, false]) {
        assert_eq!(live.contains(&format!("films:{file}")), used, "{file}");
    }
    assert_eq!(warned().await, 1, "the film of another year still waits");
    let states = rig
        .count("SELECT count(*) FROM part WHERE json_extract(body, '$.state') = 'skipped'")
        .await;
    assert_eq!(states, 1, "season 2 is held and not asked for");
}
