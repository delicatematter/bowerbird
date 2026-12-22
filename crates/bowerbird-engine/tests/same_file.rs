//! BEHAVIORS 2.21: a search that brings a Release the size of an adopted file reads its
//! torrent's file list once, and takes the file for that Release when a video in it is as long.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

mod common;

use std::sync::Arc;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{IndexerId, PartId, ReleaseId, UserId};
use bowerbird_core::plugin::TorrentFile;
use bowerbird_core::{CallContext, Caller, PartState, Release};
use bowerbird_engine::Plugins;
use bowerbird_library::MediaFile;
use bowerbird_library::media_file::{self, RecognizedBy};
use bowerbird_wants::want;
use common::{World, now};
use serde_json::json;

const NAME: &str = "Glass.Orchard.2019.1080p.BluRay.x264-OFT";
/// Off the 16 GB target, so the Want keeps looking.
const HELD: u64 = 10_000_000_000;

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

/// Three days of searches over an adopted file, the Tracker offering [`NAME`] whose torrent
/// holds a film of `video` bytes, by its Feed alone when `feed`: the file, how often the torrent was fetched, and what the
/// client was given.
async fn searched(video: u64, feed: bool) -> (MediaFile, usize, usize) {
    let world = World::new();
    let tracker = FakeFeed::new(feed);
    (tracker.torrents.lock().unwrap()).insert(NAME.into(), torrent(&[video]));
    let release = Release {
        bytes: Some(video + 5000),
        seeders: Some(50),
        info_url: Some("https://tracker.example/details/42".into()),
        site_id: Some("42".into()),
        ..common::release_from("t", NAME)
    };
    if !feed {
        tracker.find(vec![release.clone()]);
    }
    let plugins = Plugins {
        indexers: common::indexers(vec![("t", Arc::clone(&tracker) as _)]),
        profiles: common::profiles(json!({"p": {
            "levels": [{ "resolution": "1080p", "target": "8GB/h" }],
        }})),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let (_, part_id) = world
        .matched_film("Glass Orchard", 2019, "p", PartState::Available, Some(120))
        .await;
    let path = "Glass Orchard (2019)/Glass Orchard (2019).mkv";
    let on_disk = world.path("films").join(path);
    std::fs::create_dir_all(on_disk.parent().unwrap()).unwrap();
    std::fs::write(&on_disk, b"").unwrap();
    let held = part_id.clone();
    (world.store)
        .call(move |c| {
            let quality = r#"{"source":null,"resolution":"1080p","modifier":null}"#;
            common::hold(c, &held, "films", path, HELD, quality)
        })
        .await
        .unwrap();
    let start = now();
    for at in (0..3 * 24 * 3600).step_by(15 * 60) {
        if feed && at == 24 * 3600 {
            tracker.publish([release.clone()]);
            engine.follow(start + at).await;
        }
        engine.pace_at(start + at).await;
        engine.tick_at(start + at).await.unwrap();
    }
    assert!(feed || tracker.searches() > 1, "searched again");
    let fetched = tracker.fetched.lock().unwrap().len();
    (
        live(&world, part_id).await,
        fetched,
        world.client.added().len(),
    )
}

async fn live(world: &World, part_id: PartId) -> MediaFile {
    (world.store)
        .call(move |c| Ok(media_file::live(c, &part_id)?.remove(0)))
        .await
        .unwrap()
}

/// Mutation: `keep_file_list` not called: the torrent is fetched at each search; `recognize`
/// not called: the file names no Release.
#[tokio::test(start_paused = true)]
async fn an_adopted_file_as_long_as_the_torrents_film_is_that_release_after_one_read() {
    let (file, fetched, added) = searched(HELD, false).await;
    assert_eq!((fetched, added), (1, 0), "read once, and never downloaded");
    let recognized = file.recognized.unwrap();
    assert_eq!(recognized.by, RecognizedBy::FileList);
    assert_eq!(recognized.release_name, NAME);
    assert_eq!(recognized.indexer_id.as_str(), "t");
    assert_eq!(recognized.site_id.as_deref(), Some("42"));
    assert_eq!(file.release_name, None, "inferred, not what a Job recorded");
    assert_eq!(
        serde_json::to_value(file.quality).unwrap()["source"],
        "blu_ray",
        "a fact the file did not have"
    );
}

#[tokio::test(start_paused = true)]
async fn an_adopted_file_a_byte_shorter_than_the_torrents_film_stays_unknown() {
    let (file, fetched, added) = searched(HELD + 1, false).await;
    assert_eq!((fetched, added), (1, 0));
    assert_eq!(file.recognized, None);
}

/// Mutation: `accepted` not reading the list: the torrent is never fetched, as no Job starts.
#[tokio::test(start_paused = true)]
async fn a_release_only_a_feed_brings_has_its_list_read_too() {
    let (file, fetched, added) = searched(HELD, true).await;
    assert_eq!((fetched, added), (1, 0));
    assert_eq!(
        file.recognized.map(|one| one.release_name),
        Some(NAME.into())
    );
}

/// Mutation: `recognize` writing the Parts the Job would take: a refused pack takes none.
#[tokio::test(start_paused = true)]
async fn a_season_pack_names_each_adopted_episode_it_holds() {
    const PACK: &str = "Glass.Orchard.S01.1080p.BluRay.x264-OFT";
    let world = World::new();
    let videos = [5_000_000_000, 5_100_000_000];
    let tracker = FakeFeed::new(false);
    (tracker.torrents.lock().unwrap()).insert(PACK.into(), torrent(&videos));
    tracker.find(vec![Release {
        bytes: Some(videos.iter().sum::<u64>() + 5000),
        seeders: Some(50),
        ..common::release_from("t", PACK)
    }]);
    let plugins = Plugins {
        indexers: common::indexers(vec![("t", Arc::clone(&tracker) as _)]),
        profiles: common::profiles(json!({"p": {
            "levels": [{ "resolution": "1080p", "target": "8GB/h" }],
        }})),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let show = world
        .matched_show("Glass Orchard", 2019, "p", &[(1, 1), (1, 2)], Some(60))
        .await;
    let title_id = show.title.id.clone();
    (world.store)
        .call(move |c| {
            for (part, bytes) in want::parts(c, &title_id)?.iter().zip(videos) {
                let path = format!("Glass Orchard/{bytes}.mkv");
                let quality = r#"{"source":null,"resolution":"1080p","modifier":null}"#;
                common::hold(c, &part.id, "shows", &path, bytes, quality)?;
                want::set_part_state(c, &part.id, PartState::Available)?;
            }
            Ok(())
        })
        .await
        .unwrap();
    let start = now();
    for at in (0..3 * 24 * 3600).step_by(15 * 60) {
        engine.pace_at(start + at).await;
        engine.tick_at(start + at).await.unwrap();
    }
    let title_id = show.title.id.clone();
    let files = (world.store)
        .call(move |c| media_file::live_of_title(c, &title_id))
        .await
        .unwrap();
    let named: Vec<Option<String>> = (files.into_iter())
        .map(|file| file.recognized.map(|one| one.release_name))
        .collect();
    assert_eq!(named, [Some(PACK.to_owned()), Some(PACK.to_owned())]);
    assert_eq!(tracker.fetched.lock().unwrap().len(), 1);
}

/// #3199. Mutation: `found` naming the Release by [`ReleaseId::of`]: its list is not found, so
/// the row reads Same file?.
#[tokio::test]
async fn the_tuner_judges_a_release_with_a_tracker_id_by_the_list_kept_for_it() {
    let world = World::new();
    let tracker = FakeFeed::new(false);
    // Archives: no video tells, so it is judged by its score.
    let archives = torrent(&[]);
    (tracker.torrents.lock().unwrap()).insert(NAME.into(), archives);
    let indexer_id = IndexerId::new("t");
    let release_id = ReleaseId::with_site_id(&indexer_id, NAME, Some("42"));
    tracker.find(vec![Release {
        id: release_id.clone(),
        bytes: Some(HELD + 5000),
        seeders: Some(50),
        site_id: Some("42".into()),
        ..common::release_from("t", NAME)
    }]);
    let profiles = common::profiles(json!({"p": {
        "levels": [{ "resolution": "1080p", "target": "8GB/h" }],
    }}));
    let plugins = Plugins {
        indexers: common::indexers(vec![("t", Arc::clone(&tracker) as _)]),
        profiles: profiles.clone(),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let (want, part_id) = world
        .matched_film("Glass Orchard", 2019, "p", PartState::Available, Some(120))
        .await;
    (world.store)
        .call(move |c| {
            let quality = r#"{"source":null,"resolution":"1080p","modifier":null}"#;
            let path = "Glass Orchard (2019)/Glass Orchard (2019).mkv";
            common::hold(c, &part_id, "films", path, HELD, quality)
        })
        .await
        .unwrap();
    let title_id = want.title.id;
    engine.search_title(title_id.clone()).await.unwrap();
    engine.tick_at(now()).await.unwrap();

    let registry = world.registry_with(&profiles, &engine);
    let ask = |operation: &'static str, input: serde_json::Value| {
        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        let answer = registry.call(context, operation, input);
        async move { answer.await.unwrap() }
    };
    let got = ask(
        "title_get",
        json!({"title_id": title_id, "file_lists": true}),
    )
    .await;
    assert_eq!(
        got["file_lists"],
        json!([{"release_id": release_id, "files": [{"path": "Film/film.nfo", "bytes": 5000}]}])
    );
    let ranked = ask("release_rank", json!({"title_id": title_id})).await;
    let row = (ranked["releases"].as_array().unwrap().iter())
        .find(|row| row["name"] == NAME)
        .unwrap();
    assert_eq!(row["ruled_out"], "Not better", "{row:#}");
}
