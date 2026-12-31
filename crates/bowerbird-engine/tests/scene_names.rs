//! BEHAVIORS.md 5.4: scene videos inside an archive are named group first
//! (`grp-shw.s01e03.1080p`).
//! From a chosen Release to a placed file, with the real Unpack, HeaderReader and Placer on
//! a temp folder.
#![allow(clippy::unwrap_used, reason = "test helpers")]
#![allow(clippy::disallowed_methods, reason = "tests set up their own files")]

use crate::common;
use crate::zips::zip_of;

use std::path::Path;
use std::sync::Arc;

use bowerbird_core::fake::{FakeFeed, torrent_of_files};
use bowerbird_core::plugin::{ClientDownloadId, DownloadFile};
use bowerbird_core::{PartState, RefusalCause, Release};
use bowerbird_files::placer::FilePlacer;
use common::{Rig, World, hd, release_from};

const FILM: &[u8] = include_bytes!("fixtures/ffmpeg/film-1h52m-1920x800.avi");
const SAMPLE: &[u8] = include_bytes!("fixtures/recorded/sample-1m04s-576x432.avi");

fn rig(release: &str) -> Rig {
    rig_finding(FakeFeed::finding(vec![release_from("fake", release)]))
}

fn rig_finding(found: Arc<FakeFeed>) -> Rig {
    let mut world = World::with_media_paths(|dir| vec![("media", dir.join("media"))]);
    world.storage.allow_unchecked_files = false;
    Rig::with(world, hd(), |plugins| {
        plugins.indexers = common::indexers(vec![("fake", found)]);
        plugins.processor = Some(Arc::new(bowerbird_files::process::Unpack));
        plugins.container_reader = Arc::new(bowerbird_files::process::HeaderReader);
        plugins.placer = Arc::new(FilePlacer);
    })
}

fn download(rig: &Rig, relative: &str, bytes: &[u8]) -> DownloadFile {
    let path = rig.path("downloads").join(relative);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, bytes).unwrap();
    DownloadFile {
        path,
        bytes: bytes.len() as u64,
    }
}

/// Every file in the Library.
fn files(rig: &Rig) -> Vec<String> {
    fn walk(root: &Path, dir: &Path, found: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(root, &path, found);
            } else {
                found.push(
                    path.strip_prefix(root)
                        .unwrap()
                        .to_string_lossy()
                        .into_owned(),
                );
            }
        }
    }
    let root = rig.path("media");
    let mut found = Vec::new();
    walk(&root, &root, &mut found);
    found.sort();
    found
}

/// Takes `release` for Lantern Field's season-1 `episodes`, or with none for the film Copper
/// Kite. Its Download completes with each of `videos` as `{video}.avi` in `{video}.zip`, beside
/// a sample when `sampled`, a pack's in a folder each. Returns the files placed and what each
/// step said.
async fn fetched(
    release: &str,
    episodes: &[u32],
    videos: &[&str],
    sampled: bool,
) -> (Vec<String>, Vec<String>) {
    let rig = rig(release);
    let want = if episodes.is_empty() {
        let film = rig.matched_film("Copper Kite", 2019, "hd", PartState::Missing, None);
        film.await.0
    } else {
        let episodes: Vec<_> = episodes.iter().map(|number| (1, *number)).collect();
        rig.matched_show("Lantern Field", 2022, "hd", &episodes, None)
            .await
    };
    let jobs = rig.engine.search(want.id).await.unwrap();
    rig.engine.tick().await.unwrap();
    assert_eq!(rig.taken(), [release], "the release taken");
    let mut downloaded = Vec::new();
    for (n, video) in (1..).zip(videos) {
        let folder = if videos.len() > 1 {
            format!("{release}/Lantern.Field.S01E0{n}.1080p.BluRay.x264-KESTREL")
        } else {
            release.to_owned()
        };
        let zip = zip_of(&[(&format!("{video}.avi"), FILM)]);
        downloaded.push(download(&rig, &format!("{folder}/{video}.zip"), &zip));
        if sampled {
            let sample = format!("{folder}/Sample/{video}-sample.avi");
            downloaded.push(download(&rig, &sample, SAMPLE));
        }
    }
    (rig.client).complete(&ClientDownloadId::new("fake-1"), downloaded);
    rig.engine.tick().await.unwrap();
    let (_, steps) = rig.job(&rig.engine, &jobs[0]).await;
    let said = (steps.iter())
        .map(|s| format!("{} {:?}: {}", s.step, s.outcome, s.reason))
        .collect();
    (files(&rig), said)
}

const EPISODE: &str = "Lantern.Field.S01E03.1080p.BluRay.x264-KESTREL";
const PACK: &str = "Lantern.Field.S01.1080p.BluRay.x264-KESTREL";

/// An episode's video carries the group's prefix, then a short name for the show or the
/// whole one. A film's video is not judged by its name.
#[tokio::test]
async fn a_scene_release_with_videos_named_by_its_group_is_placed() {
    for (release, episodes, videos, sampled) in [
        (EPISODE, &[3][..], &["kestrel-lf.s01e03.1080p"][..], true),
        (EPISODE, &[3], &["kestrel-lanternfield.s01e03.1080p"], false),
        (
            PACK,
            &[1, 2, 3],
            &[
                "kestrel-lf.s01e01.1080p",
                "kestrel-lf.s01e02.1080p",
                "kestrel-lf.s01e03.1080p",
            ],
            true,
        ),
        (
            "Copper.Kite.2019.1080p.BluRay.x264-KESTREL",
            &[],
            &["kestrel-ck.1080p"],
            true,
        ),
    ] {
        let (placed, steps) = fetched(release, episodes, videos, sampled).await;
        assert_eq!(placed.len(), videos.len(), "{videos:?}: {steps:#?}");
    }
}

/// A pack's video that gives its season without the `S` is that episode. One whose name gives
/// no episode leaves its own missing, and the job names it.
#[tokio::test]
async fn a_pack_places_01e02_and_names_the_file_it_cannot_read() {
    let videos = |second| ["lantern.field.s01e01", second, "lantern.field.s01e03"];
    let odd = "lantern.field.01e02.ws.pdtv.xvid-kestrel";
    let (placed, steps) = fetched(PACK, &[1, 2, 3], &videos(odd), true).await;
    assert_eq!(placed.len(), 3, "{steps:#?}");

    let unread = "lantern.field.1e2.ws.pdtv.xvid-kestrel";
    let (placed, steps) = fetched(PACK, &[1, 2, 3], &videos(unread), true).await;
    assert_eq!(placed.len(), 2, "{steps:#?}");
    let failed: Vec<_> = (steps.iter())
        .filter(|s| s.starts_with("matcher Failed"))
        .collect();
    assert!(
        matches!(failed[..], [said] if said.contains("S01E02")
            && said.contains(unread)
            && !said.contains("s01e01")
            && !said.contains("sample")),
        "{steps:#?}"
    );
}

/// A pack whose folders give the season and whose files start with the episode is placed. One
/// whose list names no episode is refused before it is downloaded, unless an archive in it may
/// hold them.
#[tokio::test]
async fn a_pack_is_read_by_its_season_folders_or_refused_before_the_download() {
    const SEASONS: &str = "Lantern.Field.S01-S02.1080p.BluRay.x264-KESTREL";
    let folders = [
        "Season 1/01-Beginnings.avi",
        "Season 1/02-Gatherings Part 1.avi",
        "Season 2/01-Back.avi",
        "Season 2/02-Room 101.avi",
    ];
    let unread = ["Beginnings.avi", "Gatherings.avi", "Back.avi", "Change.avi"];
    let archived = ["Beginnings.avi", "Gatherings.avi", "season-2.rar"];
    for (case, names, taken) in [
        ("season folders", &folders[..], true),
        ("no episode named", &unread, false),
        ("an archive beside them", &archived, true),
    ] {
        let found = FakeFeed::finding(vec![Release {
            bytes: Some((names.len() * FILM.len()) as u64),
            ..release_from("fake", SEASONS)
        }]);
        let listed: Vec<(&str, &[u8])> = names.iter().map(|name| (*name, FILM)).collect();
        let torrent = torrent_of_files("Lantern Field", &listed, 1 << 20);
        (found.torrents.lock().unwrap()).insert(SEASONS.to_owned(), torrent);
        let rig = rig_finding(found);
        let episodes = [(1, 1), (1, 2), (2, 1), (2, 2)];
        let want = (rig.matched_show("Lantern Field", 2022, "hd", &episodes, None)).await;
        let jobs = rig.engine.search(want.id).await.unwrap();
        rig.engine.tick().await.unwrap();
        let sent = if taken { &[SEASONS][..] } else { &[] };
        let (_, steps) = rig.job(&rig.engine, &jobs[0]).await;
        assert_eq!(rig.taken(), sent, "{case}: {steps:#?}");
        let no_video = RefusalCause::NoVideo.as_str();
        let refused = steps.iter().any(|step| step.reason.starts_with(no_video));
        assert_eq!(refused, !taken, "{case}: {steps:#?}");
        if names != folders {
            continue;
        }
        let downloaded = (names.iter())
            .map(|name| download(&rig, &format!("Lantern Field/{name}"), FILM))
            .collect();
        (rig.client).complete(&ClientDownloadId::new("fake-1"), downloaded);
        rig.engine.tick().await.unwrap();
        let placed = files(&rig);
        let ends = ["S01E01", "S01E02", "S02E01", "S02E02"];
        assert_eq!(placed.len(), ends.len(), "{case}: {placed:?}");
        for (path, episode) in placed.iter().zip(ends) {
            assert!(path.contains(episode), "{case}: {placed:?}");
        }
    }
}

/// A pack of the show that holds another show's episode is still refused whole, whether
/// that episode's name carries the group's prefix or not.
#[tokio::test]
async fn a_scene_pack_holding_another_shows_episode_is_refused() {
    for stray in [
        "kestrel-loudmeadow.s01e02.1080p",
        "Loud.Meadow.S01E02.1080p",
    ] {
        let videos = ["kestrel-lf.s01e01.1080p", stray, "kestrel-lf.s01e03.1080p"];
        let (placed, steps) = fetched(PACK, &[1, 2, 3], &videos, true).await;
        assert_eq!(placed, Vec::<String>::new(), "{stray}: {steps:#?}");
        assert!(
            steps
                .iter()
                .any(|s| s.contains("names the show") && s.contains("not \"Lantern Field\"")),
            "{stray}: {steps:#?}"
        );
    }
}
