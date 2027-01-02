//! BEHAVIORS 2.21: a search that brings a Release the size of an adopted file reads its
//! torrent's file list once, and takes the file for that Release when a video in it is as long.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use crate::common;

use std::sync::Arc;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{IndexerId, MediaPathId, PartId, ReleaseId};
use bowerbird_core::plugin::TorrentFile;
use bowerbird_core::{LibraryPath, Mode, PartState, Release, Want};
use bowerbird_library::MediaFile;
use bowerbird_library::media_file::{self, NewMediaFile, RecognizedBy};
use bowerbird_titles::want;
use common::{DAY, Rig, World, now, release_from};
use serde_json::{Value, json};

const NAME: &str = "Glass.Orchard.2019.1080p.BluRay.x264-OFT";
/// Off the 16 GB target, so the Want keeps looking.
const HELD: u64 = 10_000_000_000;

const PATH: &str = "Glass Orchard (2019)/Glass Orchard (2019).mkv";
const QUALITY: &str =
    r#"{"source":null,"resolution":"1080p","modifier":null,"three_d":false,"interlaced":false}"#;

/// A torrent of episodes 1 on, as long as `videos`, and a .nfo; of an archive alone with none.
fn torrent(videos: &[u64]) -> TorrentFile {
    let other = if videos.is_empty() {
        "film.rar"
    } else {
        "film.nfo"
    };
    let videos: String = (1..)
        .zip(videos)
        .map(|(n, video)| format!("d6:lengthi{video}e4:pathl10:S01E{n:02}.mkvee"))
        .collect();
    TorrentFile(
        format!(
            "d4:infod5:filesl{videos}d6:lengthi5000e4:pathl8:{other}ee\
             e4:name4:Film12:piece lengthi16384e6:pieces20:{}ee",
            "0".repeat(20)
        )
        .into_bytes(),
    )
}

/// One Tracker, and a 1080p Profile `p` with a target.
fn rig(tracker: &Arc<FakeFeed>) -> Rig {
    rig_in(Mode::Active, tracker)
}

fn rig_in(mode: Mode, tracker: &Arc<FakeFeed>) -> Rig {
    let p = json!({"p": { "levels": [{ "resolution": "1080p", "target": "8GB/h" }] }});
    let mut world = World::new();
    world.mode = mode;
    Rig::with(world, p, |plugins| {
        plugins.indexers = common::indexers(vec![("tracker", tracker.clone())]);
    })
}

/// Glass Orchard (2019) held at [`HELD`] bytes, an adopted file.
async fn adopted_film(rig: &Rig) -> (Want, PartId) {
    let (want, part_id) = rig
        .matched_film("Glass Orchard", 2019, "p", PartState::Available, Some(120))
        .await;
    let held = part_id.clone();
    (rig.store)
        .call(move |c| common::hold(c, &held, "films", PATH, HELD, QUALITY))
        .await
        .unwrap();
    (want, part_id)
}

/// Two days of searches over an adopted file, the Tracker offering [`NAME`] whose torrent
/// holds a film of `video` bytes, by its Feed alone when `feed`: the file, how often the
/// torrent was fetched, and what the client was given.
async fn searched(video: u64, feed: bool) -> (MediaFile, usize, usize) {
    let tracker = FakeFeed::new(true);
    (tracker.torrents.lock().unwrap()).insert(NAME.into(), torrent(&[video]));
    let release = Release {
        bytes: Some(video + 5000),
        seeders: Some(50),
        info_url: Some("https://tracker.example/details/42".into()),
        site_id: Some("42".into()),
        ..release_from("tracker", NAME)
    };
    if !feed {
        tracker.find(vec![release.clone()]);
    }
    let rig = rig(&tracker);
    let on_disk = rig.path("films").join(PATH);
    std::fs::create_dir_all(on_disk.parent().unwrap()).unwrap();
    std::fs::write(&on_disk, b"").unwrap();
    let (want, part_id) = adopted_film(&rig).await;
    let ask = json!({ "title_id": want.title.id });
    let start = now();
    for at in (0..=2 * DAY).step_by(common::LOOK) {
        if !feed && at % DAY == 0 {
            rig.call("title_search", ask.clone()).await;
        }
        if feed && at == DAY {
            tracker.publish([release.clone()]);
            rig.engine.follow(start + at).await;
        }
        rig.pace(start + at).await;
    }
    assert!(feed || tracker.searches() > 1, "searched again");
    let fetched = tracker.fetched.lock().unwrap().len();
    let file = (rig.store)
        .call(move |c| Ok(media_file::live(c, &part_id)?.remove(0)))
        .await
        .unwrap();
    (file, fetched, rig.taken().len())
}

/// Found by a search, or brought by a Feed alone. A byte longer than the file, the torrent's
/// film is another.
#[tokio::test(start_paused = true)]
async fn an_adopted_file_as_long_as_the_torrents_film_is_that_release_after_one_read() {
    for (case, video, feed, found) in [
        ("a search", HELD, false, true),
        ("a feed", HELD, true, true),
        ("a byte longer", HELD + 1, false, false),
    ] {
        let (file, fetched, added) = searched(video, feed).await;
        assert_eq!(fetched, 1, "{case}: read once");
        assert_eq!(added, 0, "{case}: never downloaded");
        if !found {
            assert_eq!(file.recognized, None, "{case}");
            continue;
        }
        let recognized = file.recognized.unwrap();
        assert_eq!(recognized.by, Some(RecognizedBy::FileList), "{case}");
        assert_eq!(recognized.release_name, NAME, "{case}");
        assert_eq!(recognized.indexer_id.unwrap().as_str(), "tracker", "{case}");
        assert_eq!(recognized.site_id.as_deref(), Some("42"), "{case}");
        assert_eq!(
            file.release_name, None,
            "{case}: inferred, not what a job recorded"
        );
        assert_eq!(
            serde_json::to_value(file.quality).unwrap()["source"],
            "blu_ray",
            "{case}: a fact the file did not have"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn a_season_pack_names_each_adopted_episode_it_holds() {
    const PACK: &str = "Glass.Orchard.S01.1080p.BluRay.x264-OFT";
    let videos = [5_000_000_000, 5_100_000_000];
    let tracker = FakeFeed::new(true);
    (tracker.torrents.lock().unwrap()).insert(PACK.into(), torrent(&videos));
    tracker.find(vec![Release {
        bytes: Some(videos.iter().sum::<u64>() + 5000),
        seeders: Some(50),
        ..release_from("tracker", PACK)
    }]);
    let rig = rig(&tracker);
    let show = rig
        .matched_show("Glass Orchard", 2019, "p", &[(1, 1), (1, 2)], Some(60))
        .await;
    let title_id = show.title.id.clone();
    (rig.store)
        .call(move |c| {
            for (part, bytes) in want::parts(c, &title_id)?.iter().zip(videos) {
                let path = format!("Glass Orchard/{bytes}.mkv");
                common::hold(c, &part.id, "shows", &path, bytes, QUALITY)?;
                want::set_part_state(c, &part.id, PartState::Available)?;
            }
            Ok(())
        })
        .await
        .unwrap();
    let ask = json!({ "title_id": show.title.id });
    rig.call("title_search", ask).await;
    let start = now();
    for at in (0..3_600).step_by(60) {
        rig.pace(start + at).await;
    }
    let title_id = show.title.id;
    let files = (rig.store)
        .call(move |c| media_file::live_of_title(c, &title_id))
        .await
        .unwrap();
    let named: Vec<Option<String>> = (files.into_iter())
        .map(|file| file.recognized.map(|one| one.release_name))
        .collect();
    assert_eq!(named, [Some(PACK.to_owned()), Some(PACK.to_owned())]);
    assert_eq!(tracker.fetched.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn the_tuner_judges_a_release_with_a_tracker_id_by_the_list_kept_for_it() {
    let tracker = FakeFeed::new(true);
    // Archives: no video tells, so it is judged by its score.
    let archives = torrent(&[]);
    (tracker.torrents.lock().unwrap()).insert(NAME.into(), archives);
    let release_id = ReleaseId::with_site_id(&IndexerId::new("tracker"), NAME, Some("42"));
    tracker.find(vec![Release {
        id: release_id.clone(),
        bytes: Some(HELD + 5000),
        seeders: Some(50),
        site_id: Some("42".into()),
        ..release_from("tracker", NAME)
    }]);
    let rig = rig(&tracker);
    let (want, _) = adopted_film(&rig).await;
    let title_id = want.title.id;
    rig.engine.search_title(title_id.clone()).await.unwrap();
    rig.engine.tick_at(now()).await.unwrap();

    let input = json!({ "title_id": title_id, "file_lists": true });
    let got = rig.call("title_read", input).await;
    assert_eq!(
        got["file_lists"],
        json!([{"release_id": release_id, "files": [{"path": "Film/film.rar", "bytes": 5000}]}])
    );
    let ranked = rig
        .call("release_rank", json!({ "title_id": title_id }))
        .await;
    let row = (ranked["releases"].as_array().unwrap().iter())
        .find(|row| row["name"] == NAME)
        .unwrap();
    assert_eq!(row["ruled_out"], "Not better", "{row:#}");
}

const EPISODE: u64 = 5_000_000_000;
const EXTRAS: u64 = 1_500_000_000;
const PACK: &str = "Glass.Orchard.S01.1080p.BluRay.x264-OFT";
const ALONE: &str = "Glass.Orchard.S01E01.1080p.BluRay.x264-OFT";

fn sized(name: &str, bytes: u64) -> Release {
    Release {
        bytes: Some(bytes),
        seeders: Some(50),
        ..release_from("tracker", name)
    }
}

/// The episodes each Release was chosen for, fetched in Active and recorded in Shadow; a
/// film's is 0.
async fn chosen(rig: &Rig) -> Vec<Vec<u64>> {
    let payloads = (rig.store)
        .call(|c| {
            let mut statement = c.prepare(
                "SELECT payload FROM event
                 WHERE name IN ('title.shadow_matched', 'title.download_started') ORDER BY seq",
            )?;
            let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })
        .await
        .unwrap();
    (payloads.iter())
        .map(|payload| {
            let payload: Value = serde_json::from_str(payload).unwrap();
            (payload["parts"].as_array().unwrap().iter())
                .map(|part| part["number"].as_u64().unwrap_or_default())
                .collect()
        })
        .collect()
}

/// Each Release wins by its listed size, and its torrent holds the very files held.
#[tokio::test(start_paused = true)]
async fn a_release_chosen_by_its_size_is_not_taken_for_the_files_its_torrent_holds() {
    let episodes = |count: u64| (1..=count).map(|n| EPISODE + n).collect::<Vec<u64>>();
    let sum = |videos: &[u64]| videos.iter().sum::<u64>();
    let ten = episodes(10);
    let pack_of_ten = sized(PACK, sum(&ten) + 10 * EXTRAS);
    let two = episodes(2);
    let old_pack = sized(PACK, sum(&two));
    let old_single = sized(ALONE, EPISODE + 1);
    // What is offered, its videos, how many of the show's episodes are held of how many, and
    // the Release they were placed from.
    let cases = [
        (
            "eight of ten",
            pack_of_ten.clone(),
            ten.clone(),
            (8, 10),
            None,
            vec![vec![9, 10]],
        ),
        (
            // A pack is taken for two episodes or more.
            "nine of ten",
            pack_of_ten,
            ten,
            (9, 10),
            None,
            vec![],
        ),
        (
            "placed from a pack, listed alone",
            sized(ALONE, EPISODE + EXTRAS),
            vec![EPISODE + 1, EXTRAS],
            (1, 1),
            Some(old_pack),
            vec![],
        ),
        (
            "placed alone, listed in a pack",
            sized(PACK, sum(&two) + 2 * EXTRAS),
            two.clone(),
            (2, 2),
            Some(old_single),
            vec![],
        ),
        (
            "adopted, with extras",
            sized(ALONE, EPISODE + EXTRAS),
            vec![EPISODE + 1, EXTRAS],
            (1, 1),
            None,
            vec![],
        ),
        (
            "another file",
            sized(ALONE, EPISODE + EXTRAS),
            vec![EPISODE + EXTRAS],
            (1, 1),
            None,
            vec![vec![1]],
        ),
    ];
    for mode in [Mode::Active, Mode::Shadow] {
        for (case, offered, videos, (held, of), placed_from, takes) in cases.clone() {
            let tracker = FakeFeed::new(true);
            (tracker.torrents.lock().unwrap()).insert(offered.name.clone(), torrent(&videos));
            tracker.find(vec![offered]);
            let rig = rig_in(mode, &tracker);
            let numbers: Vec<(u32, u32)> = (1..=of).map(|number| (1, number)).collect();
            let show = (rig.matched_show("Glass Orchard", 2019, "p", &numbers, Some(60))).await;
            let title_id = show.title.id.clone();
            (rig.store)
                .call(move |c| {
                    for (part, n) in want::parts(c, &title_id)?.iter().zip(1..=held) {
                        let file = NewMediaFile {
                            quality: serde_json::from_str(QUALITY)?,
                            ..NewMediaFile::new(
                                part.id.clone(),
                                MediaPathId::new("shows"),
                                LibraryPath::new(format!("Glass Orchard/{n}.mkv")),
                                EPISODE + n,
                            )
                        };
                        common::on_disk(c, "shows", file.path.as_str(), file.bytes);
                        match &placed_from {
                            Some(release) => media_file::record_placed(c, &file, release)?,
                            None => media_file::record(c, &file)?,
                        };
                        want::set_part_state(c, &part.id, PartState::Available)?;
                    }
                    Ok(())
                })
                .await
                .unwrap();
            let start = now();
            for at in (0..2 * DAY).step_by(common::LOOK) {
                if at % DAY == 0 {
                    let ask = json!({ "title_id": show.title.id });
                    rig.call("title_search", ask).await;
                }
                rig.pace(start + at).await;
            }
            let again = tracker.searches() > 1 || !takes.is_empty();
            assert!(again, "{mode:?}: {case}: searched again");
            assert_eq!(chosen(&rig).await, takes, "{mode:?}: {case}");
            let fetched = tracker.fetched.lock().unwrap().len();
            assert_eq!(fetched, 1, "{mode:?}: {case}: its torrent, once");
            let added = if mode == Mode::Active { takes.len() } else { 0 };
            assert_eq!(rig.taken().len(), added, "{mode:?}: {case}");
        }
    }
}

/// The torrent has only archives: the name an import stored tells the held file, and a Release
/// of another name is taken for the same points.
#[tokio::test(start_paused = true)]
async fn an_imported_files_release_in_archives_is_not_taken_again() {
    let another = "Glass.Orchard.2019.1080p.BluRay.x264-ELSE";
    for (offered, takes) in [(NAME, vec![]), (another, vec![vec![0]])] {
        let tracker = Arc::new(FakeFeed {
            has_feed: true,
            film_points: 500,
            ..FakeFeed::default()
        });
        (tracker.torrents.lock().unwrap()).insert(offered.into(), torrent(&[]));
        tracker.find(vec![sized(offered, HELD + HELD / 50)]);
        let rig = rig(&tracker);
        let (want, part_id) = adopted_film(&rig).await;
        (rig.store)
            .call(move |c| {
                let from = IndexerId::new("other");
                let path = LibraryPath::new(PATH);
                let films = MediaPathId::new("films");
                media_file::fill_grabbed(c, &films, &path, NAME, Some(&from), 1_600_000_000)?;
                assert!(media_file::live(c, &part_id)?[0].recognized.is_some());
                Ok(())
            })
            .await
            .unwrap();
        let start = now();
        for at in (0..2 * DAY).step_by(common::LOOK) {
            if at % DAY == 0 {
                let ask = json!({ "title_id": want.title.id });
                rig.call("title_search", ask).await;
            }
            rig.pace(start + at).await;
        }
        assert_eq!(chosen(&rig).await, takes, "{offered}");
        assert_eq!(rig.taken().len(), takes.len(), "{offered}");
    }
}

/// A Shadow choice waits for a better Release; the file held, packed with extras, is none.
#[tokio::test(start_paused = true)]
async fn a_waiting_choice_does_not_give_way_to_the_file_held() {
    const CHOICE: &str = "Glass.Orchard.2019.1080p.BluRay.x264-ELM";
    let tracker = FakeFeed::new(true);
    for (name, videos) in [
        (CHOICE, vec![HELD + EXTRAS]),
        (NAME, vec![HELD, 3 * EXTRAS]),
    ] {
        (tracker.torrents.lock().unwrap()).insert(name.into(), torrent(&videos));
    }
    let rig = rig_in(Mode::Shadow, &tracker);
    adopted_film(&rig).await;
    let start = now();
    for (at, name, bytes) in [
        (0, CHOICE, HELD + EXTRAS),
        (common::LOOK, NAME, HELD + 3 * EXTRAS),
    ] {
        tracker.publish([sized(name, bytes)]);
        for minute in 0..3 {
            rig.run(start + (at + minute * 60) as i64).await;
        }
    }
    assert_eq!(chosen(&rig).await.len(), 1, "the first choice only");
    assert_eq!(*tracker.fetched.lock().unwrap(), [CHOICE, NAME]);
}
