//! #2910: a held film that runs 50% or more over its listed time raises a `file_longer`
//! Warning naming both times. The file stays, holds its Part, and nothing is searched.
//! Videos are real Matroska headers read by `HeaderReader`.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(
    clippy::disallowed_methods,
    reason = "tests lay out their own Download and Library files"
)]

mod common;

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{MediaPathId, PartId, UserId};
use bowerbird_core::plugin::{
    ClientDownloadId, Container, ContainerReader, DownloadFile, ReadFailure,
};
use bowerbird_core::{CallContext, Caller, PartState, Release, Want, WantState, WarningKind};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_files::placer::FilePlacer;
use bowerbird_rules::Profiles;
use bowerbird_wants::want;
use common::World;
use futures::future::BoxFuture;
use serde_json::{Value, json};

const MINUTE: u32 = 60;
const GB: u64 = 1_000_000_000;

/// A 1920x1080 Matroska header running `seconds`: the recorded sample with its Duration
/// rewritten.
fn mkv(seconds: u32) -> Vec<u8> {
    let mut bytes = include_bytes!("fixtures/recorded/sample-1m00s-1280x720.mkv").to_vec();
    let mut write = |id: &[u8], value: &[u8]| {
        let at = bytes.windows(id.len()).position(|w| w == id).unwrap() + id.len();
        bytes[at..at + value.len()].copy_from_slice(value);
    };
    // Duration (0x4489, a 4-byte float) in milliseconds: TimecodeScale is 1 ms.
    write(
        &[0x44, 0x89, 0x84],
        &(seconds as f32 * 1000.0).to_be_bytes(),
    );
    write(&[0xb0, 0x82], &1920u16.to_be_bytes());
    write(&[0xba, 0x82], &1080u16.to_be_bytes());
    bytes
}

/// `HeaderReader`, counting its reads.
#[derive(Default)]
struct Counted(AtomicUsize);

impl ContainerReader for Counted {
    fn read<'a>(&'a self, path: &'a Path) -> BoxFuture<'a, Result<Option<Container>, ReadFailure>> {
        self.0.fetch_add(1, Ordering::SeqCst);
        bowerbird_files::process::HeaderReader.read(path)
    }
}

async fn tick(engine: &Engine) {
    for _ in 0..3 {
        engine.tick().await.unwrap();
    }
}

/// A Library of films, each `(name, year, listed minutes)`, every one wanted under `hd`.
struct Library {
    world: World,
    engine: Engine,
    reader: Arc<Counted>,
    profiles: Profiles,
    wants: Vec<(Want, PartId)>,
}

impl Library {
    async fn new(films: &[(&str, u16, u32)]) -> Self {
        let world = World::new();
        let reader = Arc::new(Counted::default());
        let profiles = common::profiles(json!({"hd": {
            "levels": [{ "resolution": "1080p" }],
            "choose_after": "0s",
        }}));
        let plugins = Plugins {
            indexers: common::indexers(vec![(
                "tracker",
                FakeFeed::finding(vec![release(
                    "Nora.Quill.Paper.Harbor.2018.1080p.WEB-DL-GROUP",
                )]),
            )]),
            profiles: profiles.clone(),
            container_reader: reader.clone(),
            ..world.plugins()
        };
        let engine = world.engine(world.settings(), plugins);
        let mut wants = Vec::new();
        for (name, year, listed) in films {
            wants.push(
                world
                    .matched_film(name, *year, "hd", PartState::Missing, Some(*listed))
                    .await,
            );
        }
        Self {
            world,
            engine,
            reader,
            profiles,
            wants,
        }
    }

    fn write(&self, relative: &str, video: Vec<u8>) {
        let path = self.world.path("films").join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, video).unwrap();
    }

    async fn scan(&self) {
        let scanned = self.engine.scan_library().await.unwrap().unwrap();
        let films = &scanned.media_paths[&MediaPathId::new("films")];
        assert_eq!(films.refused, None, "{scanned:#?}");
        tick(&self.engine).await;
    }

    /// Each open `file_longer`: its Title, paths, expected and found, and whether dismissed.
    async fn longer(&self) -> Vec<(String, Vec<String>, Option<String>, bool)> {
        (self.world.open_warnings(WarningKind::FileLonger).await)
            .into_iter()
            .map(|w| {
                let dismissed = w.dismissed.is_some();
                (w.title.unwrap().name, w.paths, w.reason, dismissed)
            })
            .collect()
    }

    /// The first film's Want and Part states.
    async fn states(&self) -> (WantState, PartState) {
        let (want, part_id) = self.wants[0].clone();
        self.world
            .store
            .call(move |c| {
                let state = want::of_title(c, &want.title.id)?.unwrap().state;
                Ok((state, want::part(c, &part_id)?.state))
            })
            .await
            .unwrap()
    }

    async fn call(&self, operation: &'static str, input: Value) -> Value {
        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        (self.world.registry_with(&self.profiles, &self.engine))
            .call(context, operation, input)
            .await
            .unwrap()
    }
}

fn release(name: &str) -> Release {
    Release {
        bytes: Some(4 * GB),
        ..common::release_from("tracker", name)
    }
}

const PAPER_HARBOR: &str = "Nora Quill - Paper Harbor (2018)/Nora Quill - Paper Harbor (2018).mkv";

/// Quill and Lantern (91 min) placed as Nora Quill: Paper Harbor
/// (57 min listed). The Warning says both times; the file still holds its Part at its
/// Level, Done, and no search starts. Asked of `title_get`, it is served as `file_longer`.
#[tokio::test(start_paused = true)]
async fn paper_harbor_holding_a_95_minute_film_warns_and_keeps_it() {
    let library = Library::new(&[("Nora Quill: Paper Harbor", 2018, 57)]).await;
    library.write(PAPER_HARBOR, mkv(95 * MINUTE));
    library.scan().await;
    library.scan().await;
    let warned = (
        "Nora Quill: Paper Harbor".to_owned(),
        vec![PAPER_HARBOR.to_owned()],
        Some("60 min listed, 95 min found".to_owned()),
        false,
    );
    assert_eq!(library.longer().await, [warned], "raised once");
    assert_eq!(
        library.states().await,
        (WantState::Available, PartState::Available)
    );
    assert!(library.world.client.added().is_empty(), "nothing searched");
    let title_id = &library.wants[0].0.title.id;
    let got = library
        .call("title_get", json!({ "title_id": title_id }))
        .await;
    assert_eq!(
        got["file_longer"][0]["paths"],
        json!([PAPER_HARBOR]),
        "{got:#}"
    );
    assert_eq!(got["file_longer"][0]["answers"], json!([]));
    assert_eq!(got["media_files"][0]["quality"]["resolution"], "1080p");
}

/// Kingdom of Heaven's Director's Cut: 194 minutes against 144 listed, 35% over, is an extended cut.
#[tokio::test(start_paused = true)]
async fn kingdom_of_heaven_directors_cut_35_percent_over_raises_nothing() {
    let library = Library::new(&[("Kingdom of Heaven", 2005, 144)]).await;
    library.write("Kingdom of Heaven (2005)/Kingdom of Heaven (2005).mkv", mkv(194 * MINUTE));
    library.scan().await;
    assert_eq!(library.longer().await, []);
}

/// A film in two pieces runs as both together: 50 and 41 minutes against 57 listed.
#[tokio::test(start_paused = true)]
async fn a_film_in_pieces_is_compared_as_its_pieces_together() {
    let library = Library::new(&[("Nora Quill: Paper Harbor", 2018, 57)]).await;
    let folder = "Nora Quill - Paper Harbor (2018)";
    let cd1 = format!("{folder}/Nora Quill - Paper Harbor (2018) CD1.mkv");
    library.write(&cd1, mkv(50 * MINUTE));
    library.write(
        &format!("{folder}/Nora Quill - Paper Harbor (2018) CD2.mkv"),
        mkv(41 * MINUTE),
    );
    library.scan().await;
    assert_eq!(
        library.longer().await,
        [(
            "Nora Quill: Paper Harbor".to_owned(),
            vec![cd1],
            Some("60 min listed, 95 min found".to_owned()),
            false
        )]
    );
}

/// A dismissed `file_longer` stays dismissed while its file stays as it is.
#[tokio::test(start_paused = true)]
async fn a_dismissed_warning_stays_dismissed_across_a_rescan() {
    let library = Library::new(&[("Nora Quill: Paper Harbor", 2018, 57)]).await;
    library.write(PAPER_HARBOR, mkv(95 * MINUTE));
    library.scan().await;
    let id = library.world.open_warnings(WarningKind::FileLonger).await[0]
        .id
        .clone();
    library
        .call("warning_dismiss", json!({ "warning_id": id }))
        .await;
    library.scan().await;
    let open = library.world.open_warnings(WarningKind::FileLonger).await;
    assert_eq!(open.len(), 1);
    assert_eq!((&open[0].id, open[0].dismissed.is_some()), (&id, true));
}

/// A file whose headers an older build stored, with no `file_longer` then: the next scan
/// judges the stored running time and warns, without reading the file again.
#[tokio::test(start_paused = true)]
async fn a_file_read_before_this_rule_warns_at_the_next_scan_without_a_second_read() {
    let library = Library::new(&[("Nora Quill: Paper Harbor", 2018, 57)]).await;
    library.write(PAPER_HARBOR, mkv(95 * MINUTE));
    library.scan().await;
    // As an older build left it: headers stored, no Warning.
    library
        .world
        .store
        .call(|c| {
            c.execute("DELETE FROM warning", [])?;
            Ok(())
        })
        .await
        .unwrap();
    let reads = library.reader.0.load(Ordering::SeqCst);
    library.scan().await;
    assert_eq!(library.longer().await.len(), 1);
    assert_eq!(
        library.reader.0.load(Ordering::SeqCst),
        reads,
        "not read again"
    );
}

/// A film Bowerbird downloads and places itself, 59% over its listed time: the Warning is
/// raised at placement, before any scan, and the file is placed.
#[tokio::test(start_paused = true)]
async fn a_film_bowerbird_places_59_percent_over_warns_at_placement() {
    let world = World::new();
    let plugins = Plugins {
        indexers: common::indexers(vec![(
            "tracker",
            FakeFeed::finding(vec![release(
                "Nora.Quill.Paper.Harbor.2018.1080p.WEB-DL-GROUP",
            )]),
        )]),
        profiles: common::profiles(json!({"hd": {
            "levels": [{ "resolution": "1080p" }],
            "choose_after": "0s",
        }})),
        container_reader: Arc::new(bowerbird_files::process::HeaderReader),
        placer: Arc::new(FilePlacer),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let (want, _) = world
        .matched_film(
            "Nora Quill: Paper Harbor",
            2018,
            "hd",
            PartState::Missing,
            Some(57),
        )
        .await;
    engine.search(want.id).await.unwrap();
    tick(&engine).await;
    let taken = world.client.added()[0].clone();
    let path = world
        .path("downloads")
        .join(&taken.name)
        .join(format!("{}.mkv", taken.name));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, mkv(95 * MINUTE)).unwrap();
    world.client.complete(
        &ClientDownloadId::new("fake-1"),
        vec![DownloadFile {
            path,
            bytes: taken.bytes.unwrap(),
        }],
    );
    tick(&engine).await;
    let placed = world.live().await;
    assert_eq!(placed.len(), 1, "placed");
    let open: Vec<_> = (world.open_warnings(WarningKind::FileLonger).await)
        .into_iter()
        .map(|w| (w.paths, w.reason))
        .collect();
    let relative = placed[0].trim_start_matches("films:").to_owned();
    assert_eq!(
        open,
        [(
            vec![relative],
            Some("60 min listed, 95 min found".to_owned())
        )]
    );
}
