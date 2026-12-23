//! BEHAVIORS 2.21: a search that brings a Release the size of an adopted file reads its
//! torrent's file list once, and takes the file for that Release when a video in it is as long.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use crate::common;

use std::sync::Arc;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{IndexerId, PartId, ReleaseId};
use bowerbird_core::plugin::TorrentFile;
use bowerbird_core::{PartState, Release, Want};
use bowerbird_library::MediaFile;
use bowerbird_library::media_file::{self, RecognizedBy};
use bowerbird_wants::want;
use common::{DAY, Rig, now, release_from};
use serde_json::json;

const NAME: &str = "Glass.Orchard.2019.1080p.BluRay.x264-OFT";
/// Off the 16 GB target, so the Want keeps looking.
const HELD: u64 = 10_000_000_000;

const PATH: &str = "Glass Orchard (2019)/Glass Orchard (2019).mkv";
const QUALITY: &str = r#"{"source":null,"resolution":"1080p","modifier":null}"#;

/// A torrent of videos as long as `videos` and a .nfo.
fn torrent(videos: &[u64]) -> TorrentFile {
    let videos: String = (videos.iter().enumerate())
        .map(|(n, video)| format!("d6:lengthi{video}e4:pathl5:{n}.mkvee"))
        .collect();
    TorrentFile(
        format!(
            "d4:infod5:filesl{videos}d6:lengthi5000e4:pathl8:film.nfoee\
             e4:name4:Film12:piece lengthi16384e6:pieces20:{}ee",
            "0".repeat(20)
        )
        .into_bytes(),
    )
}

/// One Tracker, and a 1080p Profile `p` with a target.
fn rig(tracker: &Arc<FakeFeed>) -> Rig {
    let p = json!({"p": { "levels": [{ "resolution": "1080p", "target": "8GB/h" }] }});
    Rig::new(p, tracker)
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
            rig.call("want_search", ask.clone()).await;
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
        ("a Feed", HELD, true, true),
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
        assert_eq!(recognized.by, RecognizedBy::FileList, "{case}");
        assert_eq!(recognized.release_name, NAME, "{case}");
        assert_eq!(recognized.indexer_id.as_str(), "tracker", "{case}");
        assert_eq!(recognized.site_id.as_deref(), Some("42"), "{case}");
        assert_eq!(
            file.release_name, None,
            "{case}: inferred, not what a Job recorded"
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
    rig.call("want_search", ask).await;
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

/// #3199.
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
    let got = rig.call("title_get", input).await;
    assert_eq!(
        got["file_lists"],
        json!([{"release_id": release_id, "files": [{"path": "Film/film.nfo", "bytes": 5000}]}])
    );
    let ranked = rig
        .call("release_rank", json!({ "title_id": title_id }))
        .await;
    let row = (ranked["releases"].as_array().unwrap().iter())
        .find(|row| row["name"] == NAME)
        .unwrap();
    assert_eq!(row["ruled_out"], "Not better", "{row:#}");
}
