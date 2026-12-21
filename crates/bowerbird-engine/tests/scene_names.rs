//! #1460, BEHAVIORS.md 5.16: scene videos inside an archive are named group first
//! (`grp-shw.s01e03.1080p`).
//! From a chosen Release to a placed file, with the real Unpack, HeaderReader and Placer on
//! a temp folder.
#![allow(clippy::unwrap_used, reason = "test helpers")]
#![allow(clippy::disallowed_methods, reason = "tests set up their own files")]

mod common;

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::Path;
use std::sync::Arc;

use bowerbird_core::PartState;
use bowerbird_core::Release;
use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::IndexerId;
use bowerbird_core::plugin::{ClientDownloadId, DownloadFile, IndexerProtocol};
use bowerbird_engine::{
    Engine, EngineSettings, Indexers, Job, MatchingSettings, Plugins, StepResult,
};
use bowerbird_files::placer::FilePlacer;
use common::{World, release_from};

const FILM: &[u8] = include_bytes!("fixtures/ffmpeg/film-1h52m-1920x800.avi");
const SAMPLE: &[u8] = include_bytes!("fixtures/recorded/sample-1m04s-576x432.avi");

fn zip_of(members: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    let mut writer = zip::ZipWriter::new(&mut out);
    for (name, bytes) in members {
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        writer.start_file(*name, options).unwrap();
        writer.write_all(bytes).unwrap();
    }
    writer.finish().unwrap();
    out.into_inner()
}

struct Scene {
    world: World,
    engine: Engine,
}

fn scene(found: Vec<Release>) -> Scene {
    scene_matching(found, MatchingSettings::default())
}

fn scene_matching(found: Vec<Release>, matching: MatchingSettings) -> Scene {
    let world = World::with_media_paths(|dir| vec![("media", dir.join("media"))]);
    let indexers: Arc<Indexers> = Arc::new(move || {
        let indexer: Arc<dyn IndexerProtocol> = FakeFeed::finding(found.clone());
        BTreeMap::from([(IndexerId::new("fake"), indexer)])
    });
    let plugins = Plugins {
        indexers,
        profiles: common::profiles(serde_json::json!({"hd": {
            "levels": [{ "resolution": "1080p" }],
            "choose_after": "0s",
        }})),
        processor: Some(Arc::new(bowerbird_files::process::Unpack)),
        container_reader: Arc::new(bowerbird_files::process::HeaderReader),
        placer: Arc::new(FilePlacer),
        ..world.plugins()
    };
    let settings = EngineSettings {
        take_files_it_cannot_check: false,
        ..world.settings()
    };
    let library_config = world.library_config.clone();
    let engine = world.engine_matching(world.mode, settings, plugins, library_config, matching);
    Scene { world, engine }
}

impl Scene {
    fn download(&self, relative: &str, bytes: &[u8]) -> DownloadFile {
        let path = self.world.path("downloads").join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, bytes).unwrap();
        DownloadFile {
            path,
            bytes: bytes.len() as u64,
        }
    }

    /// A season-1 pack: each `(n, video)` is `{video}.avi` zipped as `{video}.zip` beside a
    /// sample, in episode n's folder.
    fn pack(&self, name: &str, episodes: &[(u32, &str)]) -> Vec<DownloadFile> {
        let mut files = Vec::new();
        for (n, video) in episodes {
            let folder = format!("{name}/Lantern.Field.S01E0{n}.1080p.BluRay.x264-KESTREL");
            files.push(self.download(
                &format!("{folder}/{video}.zip"),
                &zip_of(&[(&format!("{video}.avi"), FILM)]),
            ));
            files.push(self.download(&format!("{folder}/Sample/{video}-sample.avi"), SAMPLE));
        }
        files
    }

    async fn finish(&self, files: Vec<DownloadFile>, job: &Job) -> (Vec<String>, Vec<String>) {
        self.world
            .client
            .complete(&ClientDownloadId::new("fake-1"), files);
        self.engine.tick().await.unwrap();
        let (_, steps) = self.world.job(&self.engine, job).await;
        (self.files(), said(&steps))
    }

    fn files(&self) -> Vec<String> {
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
        let root = self.world.path("media");
        let mut found = Vec::new();
        walk(&root, &root, &mut found);
        found.sort();
        found
    }
}

fn said(steps: &[StepResult]) -> Vec<String> {
    steps
        .iter()
        .map(|s| format!("{} {:?}: {}", s.step, s.outcome, s.reason))
        .collect()
}

/// One episode whose video carries the group's prefix and a short name for the show.
#[tokio::test]
async fn a_scene_episode_named_by_its_group_is_placed() {
    let name = "Lantern.Field.S01E03.1080p.BluRay.x264-KESTREL";
    let s = scene(vec![release_from("fake", name)]);
    let want = s
        .world
        .matched_show("Lantern Field", 2022, "hd", &[(1, 3)], None)
        .await;
    let jobs = s.engine.search(want.id.clone()).await.unwrap();
    s.engine.tick().await.unwrap();
    assert_eq!(s.world.client.added().len(), 1);
    let files = vec![
        s.download(
            &format!("{name}/kestrel-lf.s01e03.1080p.zip"),
            &zip_of(&[("kestrel-lf.s01e03.1080p.avi", FILM)]),
        ),
        s.download(
            &format!("{name}/Sample/kestrel-lf.s01e03.1080p-sample.avi"),
            SAMPLE,
        ),
    ];
    let (placed, steps) = s.finish(files, &jobs[0]).await;
    assert_eq!(placed.len(), 1, "{steps:#?}");
}

/// One episode, the group's prefix before the whole show name.
#[tokio::test]
async fn a_scene_episode_with_the_full_name_after_the_group_is_placed() {
    let name = "Lantern.Field.S01E03.1080p.BluRay.x264-KESTREL";
    let s = scene(vec![release_from("fake", name)]);
    let want = s
        .world
        .matched_show("Lantern Field", 2022, "hd", &[(1, 3)], None)
        .await;
    let jobs = s.engine.search(want.id.clone()).await.unwrap();
    s.engine.tick().await.unwrap();
    let files = vec![s.download(
        &format!("{name}/kestrel-lanternfield.s01e03.1080p.zip"),
        &zip_of(&[("kestrel-lanternfield.s01e03.1080p.avi", FILM)]),
    )];
    let (placed, steps) = s.finish(files, &jobs[0]).await;
    assert_eq!(placed.len(), 1, "{steps:#?}");
}

/// A season pack whose videos are all named by the group.
#[tokio::test]
async fn a_scene_pack_named_by_its_group_is_placed() {
    let name = "Lantern.Field.S01.1080p.BluRay.x264-KESTREL";
    let s = scene(vec![release_from("fake", name)]);
    let want = s
        .world
        .matched_show("Lantern Field", 2022, "hd", &[(1, 1), (1, 2), (1, 3)], None)
        .await;
    let jobs = s.engine.search(want.id.clone()).await.unwrap();
    s.engine.tick().await.unwrap();
    assert_eq!(s.world.client.added().len(), 1);
    let files = s.pack(
        name,
        &[
            (1, "kestrel-lf.s01e01.1080p"),
            (2, "kestrel-lf.s01e02.1080p"),
            (3, "kestrel-lf.s01e03.1080p"),
        ],
    );
    let (placed, steps) = s.finish(files, &jobs[0]).await;
    assert_eq!(placed.len(), 3, "{steps:#?}");
}

/// A pack of the show that holds another show's episode is still refused whole, whether
/// that episode's name carries the group's prefix or not.
#[tokio::test]
async fn a_scene_pack_holding_another_shows_episode_is_refused() {
    for stray in [
        "kestrel-loudmeadow.s01e02.1080p",
        "Loud.Meadow.S01E02.1080p",
    ] {
        let name = "Lantern.Field.S01.1080p.BluRay.x264-KESTREL";
        let s = scene(vec![release_from("fake", name)]);
        let want = s
            .world
            .matched_show("Lantern Field", 2022, "hd", &[(1, 1), (1, 2), (1, 3)], None)
            .await;
        let jobs = s.engine.search(want.id.clone()).await.unwrap();
        s.engine.tick().await.unwrap();
        let files = s.pack(
            name,
            &[
                (1, "kestrel-lf.s01e01.1080p"),
                (2, stray),
                (3, "kestrel-lf.s01e03.1080p"),
            ],
        );
        let (placed, steps) = s.finish(files, &jobs[0]).await;
        assert_eq!(placed, Vec::<String>::new(), "{stray}: {steps:#?}");
        assert!(
            steps
                .iter()
                .any(|s| s.contains("names the show") && s.contains("not \"Lantern Field\"")),
            "{stray}: {steps:#?}"
        );
    }
}

/// #2917: with `matching.refuse_file_of_another_episode` off a video's name is not read, and the pack is placed.
///
/// Mutation: `matching.refuse_file_of_another_episode` not read: nothing is placed.
#[tokio::test]
async fn another_shows_episode_in_a_pack_is_placed_with_refuse_file_of_another_episode_off() {
    let name = "Lantern.Field.S01.1080p.BluRay.x264-KESTREL";
    let off = MatchingSettings {
        refuse_file_of_another_episode: false,
        ..MatchingSettings::default()
    };
    let s = scene_matching(vec![release_from("fake", name)], off);
    let want = s
        .world
        .matched_show("Lantern Field", 2022, "hd", &[(1, 1), (1, 2), (1, 3)], None)
        .await;
    let jobs = s.engine.search(want.id.clone()).await.unwrap();
    s.engine.tick().await.unwrap();
    let files = s.pack(
        name,
        &[
            (1, "kestrel-lf.s01e01.1080p"),
            (2, "Loud.Meadow.S01E02.1080p"),
            (3, "kestrel-lf.s01e03.1080p"),
        ],
    );
    let (placed, steps) = s.finish(files, &jobs[0]).await;
    assert_eq!(placed.len(), 3, "{steps:#?}");
}

/// A film's video named by the group with the film's name short is placed: a film's video
/// is not judged by its name.
#[tokio::test]
async fn a_scene_film_named_by_its_group_is_placed() {
    let name = "Copper.Kite.2019.1080p.BluRay.x264-KESTREL";
    let s = scene(vec![release_from("fake", name)]);
    let (want, _) = s
        .world
        .matched_film("Copper Kite", 2019, "hd", PartState::Missing, None)
        .await;
    let jobs = s.engine.search(want.id.clone()).await.unwrap();
    s.engine.tick().await.unwrap();
    assert_eq!(s.world.client.added().len(), 1);
    let files = vec![
        s.download(
            &format!("{name}/kestrel-ck.1080p.zip"),
            &zip_of(&[("kestrel-ck.1080p.avi", FILM)]),
        ),
        s.download(
            &format!("{name}/Sample/kestrel-ck.1080p-sample.avi"),
            SAMPLE,
        ),
    ];
    let (placed, steps) = s.finish(files, &jobs[0]).await;
    assert_eq!(placed.len(), 1, "{steps:#?}");
}
