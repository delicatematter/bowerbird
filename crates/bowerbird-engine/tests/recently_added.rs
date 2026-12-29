//! `title_list` sorted by `added`: the Title whose newest file arrived last comes first.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(clippy::disallowed_methods, reason = "tests set up their own files")]

use crate::common;

use std::time::{Duration, UNIX_EPOCH};

use bowerbird_compare::import::{FoundFile, SourceItem, import_item};
use bowerbird_core::id::{MediaPathId, ProfileId};
use bowerbird_core::{ExternalIds, Kind, LibraryPath, PartNumber, PartState, date};
use common::{Rig, World, hd};
use serde_json::{Value, json};

const HOUR: i64 = 3600;
const YEAR: i64 = 365 * 24 * HOUR;

const HARBOR: &str = "Copper Harbor (2019)/Copper Harbor (2019).mkv";
const LANTERN: &str = "Dune Lantern (2021)/Dune Lantern (2021).mkv";
const BAY: [&str; 2] = [
    "Lantern Bay/Season 1/Lantern.Bay.S01E01.mkv",
    "Lantern Bay/Season 1/Lantern.Bay.S01E02.mkv",
];
const MOSS: [&str; 2] = [
    "Moss Lane/Season 1/Moss.Lane.S01E01.mkv",
    "Moss Lane/Season 1/Moss.Lane.S01E02.mkv",
];

fn write(rig: &Rig, path: &str, bytes: &[u8], at: i64) {
    let on_disk = rig.path("films").join(path);
    std::fs::create_dir_all(on_disk.parent().unwrap()).unwrap();
    std::fs::write(&on_disk, bytes).unwrap();
    let file = std::fs::File::options().write(true).open(on_disk).unwrap();
    let at = UNIX_EPOCH + Duration::from_secs(at.try_into().unwrap());
    file.set_modified(at).unwrap();
}

/// As the Import brings an unmonitored film or show in: each file by its episode of season 1, a
/// film's by none, with when the source took it in.
async fn import(rig: &Rig, id: u64, name: &str, files: &[(&str, Option<u32>, Option<i64>)]) {
    let kind = match files[0].1 {
        Some(_) => Kind::Show,
        None => Kind::Film,
    };
    let item = SourceItem {
        kind,
        name: name.into(),
        year: None,
        ids: ExternalIds {
            tmdb_id: (kind == Kind::Film).then_some(id),
            tvdb_id: kind.is_show().then_some(id),
            ..ExternalIds::default()
        },
        monitored: false,
        show: None,
        files: vec![],
        tags: vec![],
        root_folder: None,
        folder: None,
        media_path_id: None,
        quality_profile: None,
    };
    let found: Vec<FoundFile> = (files.iter())
        .map(|&(path, episode, imported_at)| FoundFile {
            media_path_id: MediaPathId::new("films"),
            path: LibraryPath::new(path),
            bytes: std::fs::metadata(rig.path("films").join(path))
                .unwrap()
                .len(),
            episodes: (episode.map(|number| PartNumber { season: 1, number }))
                .into_iter()
                .collect(),
            read: Some(bowerbird_library::FileRead::unread()),
            imported_at,
            told: Default::default(),
            tracker: None,
        })
        .collect();
    let import = move |c: &mut rusqlite::Connection| {
        let transaction = c.transaction()?;
        let profile_id = ProfileId::new("hd");
        import_item(&transaction, &item, &found, &[], &profile_id, None)?;
        transaction.commit()?;
        Ok(())
    };
    rig.store.call(import).await.unwrap();
}

/// Each Title's name and `added_at`, in the order served.
async fn listed(rig: &Rig) -> Vec<(String, Option<i64>)> {
    let listed = rig
        .call("title_list", json!({"sort": "added", "held": null}))
        .await;
    (listed["items"].as_array().unwrap().iter())
        .map(|item| {
            let added = item["added_at"].as_str();
            let name = item["title"]["name"].as_str().unwrap().to_owned();
            (name, added.map(|at| date::seconds(at).unwrap()))
        })
        .collect()
}

/// Radarr's films come in before Sonarr's shows, so the order the Titles were made in says
/// nothing. Imported with no time read, as an older build recorded files, a scan dates each by
/// its time on disk. A show is as new as its newest episode, and a Title with no file comes
/// last. The source's own date then stands over the disk's, but not on a file that replaced
/// one here: nothing new arrived.
#[tokio::test(start_paused = true)]
async fn the_title_whose_newest_file_arrived_last_is_first() {
    let rig = Rig::with(World::new(), json!({}), |_| {});
    let now = date::now_seconds();
    for (path, at) in [
        (HARBOR, now - 3 * HOUR),
        (LANTERN, now - 9 * YEAR),
        (BAY[0], now - 3 * YEAR),
        (BAY[1], now - 2 * YEAR),
        (MOSS[0], now - 5 * YEAR),
        (MOSS[1], now - 2 * HOUR),
    ] {
        write(&rig, path, b"video", at);
    }
    rig.matched_film("Only Wanted", 2020, "hd", PartState::Missing, None)
        .await;
    import(&rig, 1, "Copper Harbor", &[(HARBOR, None, None)]).await;
    import(&rig, 2, "Dune Lantern", &[(LANTERN, None, None)]).await;
    let episodes = |[one, two]: [&'static str; 2]| [(one, Some(1), None), (two, Some(2), None)];
    import(&rig, 3, "Moss Lane", &episodes(MOSS)).await;
    import(&rig, 4, "Lantern Bay", &episodes(BAY)).await;

    rig.engine.scan_library().await.unwrap().unwrap();
    let dated = |name: &str, ago: i64| (name.to_owned(), Some(now - ago));
    let wanted = ("Only Wanted".to_owned(), None);
    assert_eq!(
        listed(&rig).await,
        [
            dated("Moss Lane", 2 * HOUR),
            dated("Copper Harbor", 3 * HOUR),
            dated("Lantern Bay", 2 * YEAR),
            dated("Dune Lantern", 9 * YEAR),
            wanted.clone(),
        ],
        "by the files' times on disk"
    );

    let by_radarr = [(LANTERN, None, Some(now - HOUR))];
    import(&rig, 2, "Dune Lantern", &by_radarr).await;
    let after_radarr = [
        dated("Dune Lantern", HOUR),
        dated("Moss Lane", 2 * HOUR),
        dated("Copper Harbor", 3 * HOUR),
        dated("Lantern Bay", 2 * YEAR),
        wanted,
    ];
    assert_eq!(listed(&rig).await, after_radarr, "by Radarr's date");
    let page = rig
        .call("title_list", json!({"sort": "added", "limit": 1}))
        .await;
    let title_id = &page["items"][0]["title"]["id"];
    let read = rig.call("title_read", json!({"title_id": title_id})).await;
    let on_page = &read["media_files"][0]["added_at"];
    assert_eq!(
        on_page,
        &Value::from(date::timestamp(now - HOUR)),
        "its page"
    );

    write(&rig, HARBOR, b"a longer video", now);
    rig.engine.scan_library().await.unwrap().unwrap();
    import(&rig, 1, "Copper Harbor", &[(HARBOR, None, Some(now))]).await;
    assert_eq!(
        listed(&rig).await,
        after_radarr,
        "Copper Harbor's file replaced"
    );
}

/// A listed film, a listed show's folder and a video nobody could name each have their time on disk
/// as soon as a person imports them, with no scan after it.
#[tokio::test]
async fn an_imported_file_has_its_time_on_disk_at_once() {
    const UNNAMED: &str = "Salt.mkv";
    let rig = Rig::with(World::new(), hd(), |_| {});
    let now = date::now_seconds();
    for (path, at) in [
        (LANTERN, now - 9 * YEAR),
        (BAY[0], now - 3 * YEAR),
        (BAY[1], now - 2 * YEAR),
        (UNNAMED, now - YEAR),
    ] {
        write(&rig, path, b"video", at);
    }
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
    for (path, kind, name, year) in [
        (LANTERN, "film", "Dune Lantern", Some(2021)),
        ("Lantern Bay", "show", "Lantern Bay", None),
        (UNNAMED, "film", "Salt", Some(2010)),
    ] {
        let input = json!({"media_path_id": "films", "path": path, "profile_id": "hd",
            "kind": kind, "name": name, "year": year});
        common::call(&registry, "library_adopt", input).await;
    }
    let dated = |name: &str, ago: i64| (name.to_owned(), Some(now - ago));
    assert_eq!(
        listed(&rig).await,
        [
            dated("Salt", YEAR),
            dated("Lantern Bay", 2 * YEAR),
            dated("Dune Lantern", 9 * YEAR),
        ]
    );
}
