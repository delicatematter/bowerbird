//! A film or show that waits on the Import tab is used when somebody asks for it (BEHAVIORS.md
//! 8.8): what it has on disk is not downloaded.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]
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

/// Scans, and answers the Import tab's operations.
async fn imports(rig: &Rig) -> bowerbird_core::Registry {
    let scan = rig.engine.library_scan();
    scan.scan(Default::default()).await.unwrap();
    let mut registry = rig.registry();
    bowerbird_library::register(
        &mut registry,
        &rig.store,
        &rig.bus,
        &rig.library_config,
        &rig.profiles,
        scan,
        &Default::default(),
        &bowerbird_wants::testing::no_remove_refused(),
        &rig.engine.facts_of(),
    )
    .unwrap();
    registry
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

/// The second folder of an imported show stays on the Import tab: what it holds is never downloaded,
/// whatever asks for it.
#[tokio::test(start_paused = true)]
async fn a_folder_left_on_import_is_not_downloaded_again() {
    const FILES: [&str; 3] = [
        "Moss Lane/Season 01/Moss Lane - S01E01 1080p.mkv",
        "Moss Lane (2024)/Season 01/Moss Lane - S01E02 1080p.mkv",
        "Moss Lane (2024)/Season 02/Moss Lane - S02E01 1080p.mkv",
    ];
    const OFFERED: [&str; 3] = [
        "Moss.Lane.S01E02.1080p.WEB-DL-X",
        "Moss.Lane.S02E01.1080p.WEB-DL-X",
        "Moss.Lane.S02E02.1080p.WEB-DL-X",
    ];
    for (asks, with, taken) in [
        ("title_search", json!({}), &[][..]),
        (
            "title_update",
            json!({"seasons_wanted": [2]}),
            &[OFFERED[2]],
        ),
    ] {
        let aired = "2024-03-01";
        let episodes = [(1, 1, aired), (1, 2, aired), (2, 1, aired), (2, 2, aired)];
        let titles = vec![show("Moss Lane", 7, ShowStatus::Ended, &episodes)];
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
        let registry = imports(&rig).await;
        let input = json!({"media_path_id": "films", "path": "Moss Lane", "kind": "show",
                           "name": "Moss Lane", "year": 2024, "ids": {"tmdb_id": 7},
                           "profile_id": "hd"});
        let imported = common::call(&registry, "library_adopt", input).await;
        rig.pace(common::now()).await;
        let live = rig.live().await;
        assert_eq!(live.len(), 1, "the other folder waits: {live:?}");

        let mut input = with;
        input["title_id"] = imported["title"]["id"].clone();
        rig.call(asks, input).await;
        rig.pace(common::now()).await;
        rig.tick().await;
        assert_eq!(rig.taken(), taken, "{asks}");
        let live = rig.live().await;
        for file in FILES {
            assert!(live.contains(&format!("films:{file}")), "{asks} {file}");
        }
    }
}

/// A show in a folder on each of two disks: the match the first import brings leaves the row of the
/// second alone, so its own import, in either order, wants its seasons too.
#[tokio::test(start_paused = true)]
async fn each_folder_of_an_imported_show_waits_for_its_own_import() {
    const FOLDERS: [(&str, u32); 2] = [("Moss Lane", 1), ("Moss Lane (2024)", 2)];
    for order in [[0, 1], [1, 0]] {
        let aired = "2024-03-01";
        let episodes = [(1, 1, aired), (1, 2, aired), (2, 1, aired), (2, 2, aired)];
        let titles = vec![show("Moss Lane", 7, ShowStatus::Ended, &episodes)];
        let rig = Rig::with(World::new(), hd(), |plugins| {
            plugins.metadata_source = Arc::new(FakeMetadataSource { titles });
        });
        for (folder, season) in FOLDERS {
            let file = format!("{folder}/Season {season}/Moss Lane - S0{season}E01 1080p.mkv");
            let path = rig.path("films").join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, folder).unwrap();
        }
        let registry = imports(&rig).await;
        for (left, at) in order.into_iter().enumerate() {
            let (path, _) = FOLDERS[at];
            let input = json!({"media_path_id": "films", "path": path, "kind": "show",
                               "name": "Moss Lane", "year": 2024, "ids": {"tmdb_id": 7},
                               "profile_id": "hd"});
            common::call(&registry, "library_adopt", input).await;
            rig.pace(common::now()).await;
            rig.tick().await;
            let listed = common::call(&registry, "library_unmatched", json!({})).await;
            let rows = listed["items"].as_array().unwrap().len();
            assert_eq!(rows, 1 - left, "{order:?}");
        }
        let counted = rig
            .count(
                "SELECT sum(json_extract(body, '$.state') = 'available') * 10
                     + sum(json_extract(body, '$.state') = 'missing') FROM part",
            )
            .await;
        assert_eq!(counted, 22, "held, then missing: {order:?}");
    }
}
