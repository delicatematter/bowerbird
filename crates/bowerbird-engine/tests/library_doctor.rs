//! #2928: Library Doctor. `title_list` serves each held Title's findings, from the checks a
//! scan and Verify already make; `file.ignore` sets a file's aside and `file.replace` fetches
//! another Release for it by a person's hand. Real scans, real Matroska headers and the real
//! Placer over a temp folder.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(
    clippy::disallowed_methods,
    reason = "tests lay out their own Download and Library files"
)]

use crate::common;

use std::path::Path;
use std::sync::Arc;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{MediaPathId, TitleId, UserId};
use bowerbird_core::plugin::{ClientDownloadId, DownloadFile};
use bowerbird_core::{CallContext, Caller, Mode, PartState, Release};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_files::placer::FilePlacer;
use bowerbird_rules::Profiles;
use bowerbird_wants::warning;
use common::World;
use serde_json::{Value, json};

const MINUTE: u32 = 60;
const GB: u64 = 1_000_000_000;

/// A 1920x1080 Matroska header running `seconds`, with its audio: the recorded sample with
/// its Duration rewritten.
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

fn release(name: &str) -> Release {
    Release {
        bytes: Some(4 * GB),
        ..common::release_from("tracker", name)
    }
}

async fn tick(engine: &Engine) {
    for _ in 0..3 {
        engine.tick().await.unwrap();
    }
}

struct Library {
    world: World,
    engine: Engine,
    profiles: Profiles,
}

impl Library {
    /// A Tracker finding `releases`, a 1080p Profile `hd`.
    fn new(releases: Vec<Release>) -> Self {
        Self::deleting(releases, true)
    }

    /// As [`Self::new`], with `storage.delete_files_of_removed_titles` as given.
    fn deleting(releases: Vec<Release>, delete_files: bool) -> Self {
        let mut world = World::new();
        let profiles = common::profiles(json!({"hd": {
            "levels": [{ "resolution": "1080p" }],
        }}));
        world.storage.delete_files_of_removed_titles = delete_files;
        let engine = Self::engine(&world, &profiles, releases);
        Self {
            world,
            engine,
            profiles,
        }
    }

    fn engine(world: &World, profiles: &Profiles, releases: Vec<Release>) -> Engine {
        let plugins = Plugins {
            indexers: common::indexers(vec![("tracker", FakeFeed::finding(releases))]),
            profiles: profiles.clone(),
            container_reader: Arc::new(bowerbird_files::process::HeaderReader),
            placer: Arc::new(FilePlacer),
            ..world.plugins()
        };
        world.engine(world.settings(), plugins)
    }

    /// A restart in Shadow, over the same store and files.
    fn restart_in_shadow(&mut self) {
        self.world.mode = Mode::Shadow;
        self.engine = Self::engine(&self.world, &self.profiles, Vec::new());
    }

    fn on_disk(&self, relative: &str) -> bool {
        self.world.path("films").join(relative).exists()
    }

    /// The Title's live files, by path.
    async fn held(&self, title_id: &TitleId) -> Vec<Value> {
        let got = self
            .call("title_get", json!({ "title_id": title_id }))
            .await;
        (got["media_files"].as_array().unwrap().iter())
            .map(|file| file["path"].clone())
            .collect()
    }

    /// `library_unmatched`'s `extra_video` rows: path, and each file's path and Title.
    async fn extras(&self) -> Vec<Value> {
        let listed = (self.call("library_unmatched", json!({ "reasons": ["extra_video"] }))).await;
        (listed["items"].as_array().unwrap().iter())
            .map(|item| {
                let files: Vec<Value> = (item["files"].as_array().into_iter().flatten())
                    .map(|file| {
                        json!([
                            file["path"],
                            file["title_id"].is_string(),
                            file["resolution"]
                        ])
                    })
                    .collect();
                json!([item["path"], files])
            })
            .collect()
    }

    /// The paths waiting in the Unmatched tab and those set aside.
    async fn unmatched(&self) -> (Vec<Value>, Value) {
        let listed = self.call("library_unmatched", json!({})).await;
        let waiting = (listed["items"].as_array().unwrap().iter())
            .map(|item| item["path"].clone())
            .collect();
        (waiting, listed["ignored"]["films"].clone())
    }

    /// A held film listed `listed` minutes, its one file `video` at `relative`.
    async fn film(
        &self,
        name: &str,
        year: u16,
        listed: u32,
        relative: &str,
        video: Vec<u8>,
    ) -> TitleId {
        let (want, _) = (self.world)
            .matched_film(name, year, "hd", PartState::Missing, Some(listed))
            .await;
        self.write(relative, video);
        want.title.id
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

    async fn call(&self, operation: &'static str, input: Value) -> Value {
        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        let mut registry = self.world.registry_with(&self.profiles, &self.engine);
        bowerbird_library::register(
            &mut registry,
            &self.world.store,
            &self.world.bus,
            &self.world.library_config,
            self.engine.library_scan(),
            &Default::default(),
            &bowerbird_wants::testing::no_remove_refused(),
            &self.engine.facts_of(),
        )
        .unwrap();
        registry.call(context, operation, input).await.unwrap()
    }

    /// The Title's findings as `title_list` serves them: kind, minutes found and listed, the
    /// reason or the other Title, and whether ignored.
    async fn findings(&self, title_id: &TitleId) -> Vec<Value> {
        let listed = self.call("title_list", json!({ "held": true })).await;
        let row = (listed["items"].as_array().unwrap().iter())
            .find(|row| row["title"]["id"] == json!(title_id))
            .unwrap_or_else(|| panic!("{title_id} not listed: {listed:#}"))
            .clone();
        (row["findings"].as_array().unwrap().iter())
            .map(|finding| {
                json!([
                    finding["kind"],
                    finding["found_minutes"],
                    finding["listed_minutes"],
                    finding["reason"],
                    finding["other"],
                    finding["ignored"],
                ])
            })
            .collect()
    }

    /// The first finding's file, as `file.replace` and `file.ignore` name it.
    async fn finding_file(&self, title_id: &TitleId) -> Value {
        let listed = self.call("title_list", json!({ "held": true })).await;
        let row = (listed["items"].as_array().unwrap().iter())
            .find(|row| row["title"]["id"] == json!(title_id))
            .unwrap()
            .clone();
        row["findings"][0]["media_file_id"].clone()
    }

    /// Queues `changes` and runs the queue to its end.
    async fn apply(&self, changes: Value) -> Value {
        let added = self.call("task_add", json!({ "changes": changes })).await;
        self.engine.run_tasks().await;
        added
    }

    /// The Download of the `index`th Release taken completes with `video`.
    async fn download(&self, index: usize, video: Vec<u8>) {
        tick(&self.engine).await;
        let taken = self.world.client.added()[index].clone();
        let path =
            (self.world.path("downloads").join(&taken.name)).join(format!("{}.mkv", taken.name));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, video).unwrap();
        let id = ClientDownloadId::new(format!("fake-{}", index + 1));
        let bytes = taken.bytes.unwrap();
        self.world
            .client
            .complete(&id, vec![DownloadFile { path, bytes }]);
        tick(&self.engine).await;
    }

    fn taken(&self) -> Vec<String> {
        (self.world.client.added().into_iter())
            .map(|release| release.name)
            .collect()
    }
}

const HARBOR: &str = "Harbor of Glass (2019)/Harbor of Glass (2019).mkv";
const PAPER_HARBOR: &str = "Nora Quill - Paper Harbor (2018)/Nora Quill - Paper Harbor (2018).mkv";

/// A file of Harbor of Glass holds 20 of its 120 minutes.
#[tokio::test(start_paused = true)]
async fn harbor_of_glass_20_of_120_minutes_reads_short() {
    let library = Library::new(Vec::new());
    let title_id =
        (library.film("Harbor of Glass", 2019, 120, HARBOR, mkv(20 * MINUTE))).await;
    library.scan().await;
    assert_eq!(
        library.findings(&title_id).await,
        [json!(["short", 20, 120, null, null, false])]
    );
}

/// Kingdom of Heaven's Director's Cut runs a third over its listed time: an extended cut, no finding.
#[tokio::test(start_paused = true)]
async fn kingdom_of_heaven_at_a_third_over_its_listed_time_reads_nothing() {
    let library = Library::new(Vec::new());
    let kingdom = "Kingdom of Heaven (2005)/Kingdom of Heaven (2005).mkv";
    let title_id = library
        .film("Kingdom of Heaven", 2005, 144, kingdom, mkv(194 * MINUTE))
        .await;
    library.scan().await;
    assert_eq!(library.findings(&title_id).await, Vec::<Value>::new());
}

/// a special holding another film: 95 minutes against 60 listed.
#[tokio::test(start_paused = true)]
async fn paper_harbor_holding_95_of_60_minutes_reads_long() {
    let library = Library::new(Vec::new());
    let title_id = library
        .film(
            "Nora Quill: Paper Harbor",
            2018,
            57,
            PAPER_HARBOR,
            mkv(95 * MINUTE),
        )
        .await;
    library.scan().await;
    assert_eq!(
        library.findings(&title_id).await,
        [json!(["long", 95, 60, null, null, false])]
    );
}

/// shorts that are not valid video: its headers do not parse at two
/// scans in a row (8.1).
#[tokio::test(start_paused = true)]
async fn a_file_that_is_not_valid_video_reads_unreadable() {
    let library = Library::new(Vec::new());
    let relative = "Porky in Wackyland (1938)/Porky in Wackyland (1938).mkv";
    let title_id = library
        .film(
            "Porky in Wackyland",
            1938,
            8,
            relative,
            b"\x1a\x45\xdf\xa3 not a video".repeat(64),
        )
        .await;
    library.scan().await;
    library.scan().await;
    assert_eq!(
        library.findings(&title_id).await,
        [json!(["unreadable", null, null, "unreadable", null, false])]
    );
}

/// An episode listed at 60 minutes, and a file that holds 25. A source lists
/// a show's usual time for an episode it has no time for, and the store cannot tell which, so
/// no episode is judged short or long (8.1).
#[tokio::test(start_paused = true)]
async fn the_long_night_25_of_60_minutes_reads_nothing_as_no_episode_time_is_its_own() {
    let library = Library::new(Vec::new());
    let want = library
        .world
        .matched_show("Lantern Street", 2014, "hd", &[(4, 6)], Some(60))
        .await;
    library.write(
        "Lantern Street (2014)/Season 04/Lantern Street - S04E06 - The Long Night.mkv",
        mkv(25 * MINUTE),
    );
    library.scan().await;
    assert_eq!(library.findings(&want.title.id).await, Vec::<Value>::new());
}

/// Two Titles for one stand-up special, kept apart by a `not_merged`: each reads `duplicate`
/// naming the other.
#[tokio::test(start_paused = true)]
async fn two_titles_for_evergreen_nora_quill_read_duplicate() {
    let library = Library::new(Vec::new());
    let one = library
        .film(
            "Evergreen Nora Quill",
            2020,
            67,
            "Evergreen Nora Quill (2017)/Evergreen Nora Quill (2017).mkv",
            mkv(67 * MINUTE),
        )
        .await;
    let other = library
        .film(
            "Nora Quill: Evergreen",
            2020,
            67,
            "Nora Quill - Evergreen (2017)/Nora Quill - Evergreen (2017).mkv",
            mkv(67 * MINUTE),
        )
        .await;
    library.scan().await;
    let (a, b) = (one.clone(), other.clone());
    library
        .world
        .store
        .call(move |c| {
            warning::not_merged(
                c,
                &a,
                &b,
                (bowerbird_core::KeptApart::BothHold, "both hold files"),
                "not merged".into(),
            )
        })
        .await
        .unwrap();
    assert_eq!(
        library.findings(&one).await,
        [json!([
            "duplicate",
            null,
            null,
            null,
            "Nora Quill: Evergreen 2017",
            false
        ])]
    );
    assert_eq!(
        library.findings(&other).await,
        [json!([
            "duplicate",
            null,
            null,
            null,
            "Evergreen Nora Quill 2017",
            false
        ])]
    );
}

/// Ignore is stored: the finding stays ignored after the next scan, and returns after Unignore.
#[tokio::test(start_paused = true)]
async fn an_ignored_finding_stays_ignored_after_the_next_scan_and_returns_after_unignore() {
    let library = Library::new(Vec::new());
    let title_id =
        (library.film("Harbor of Glass", 2019, 120, HARBOR, mkv(20 * MINUTE))).await;
    library.scan().await;
    let file = library.finding_file(&title_id).await;
    let ignore =
        |ignored| json!([{ "kind": "file.ignore", "media_file_id": file, "ignored": ignored }]);
    library.apply(ignore(true)).await;
    library.scan().await;
    assert_eq!(
        library.findings(&title_id).await,
        [json!(["short", 20, 120, null, null, true])]
    );
    library.apply(ignore(false)).await;
    assert_eq!(
        library.findings(&title_id).await,
        [json!(["short", 20, 120, null, null, false])]
    );
}

/// Replace on a Locked Title: it searches past Locked, though the held file is whole and at
/// the Profile's Level. A new file 30 minutes long, far from both the held 95 and the listed
/// 60, is refused (5.42) and the held file stays; the next Release's 60 minutes replaces it.
/// The Title stays Locked.
#[tokio::test(start_paused = true)]
async fn replace_on_a_locked_title_places_only_a_file_that_passes_the_checks() {
    let library = Library::new(vec![
        release("Nora.Quill.Paper.Harbor.2018.1080p.WEB-DL-AAA"),
        release("Nora.Quill.Paper.Harbor.2018.1080p.WEB-DL-BBB"),
    ]);
    let title_id = library
        .film(
            "Nora Quill: Paper Harbor",
            2018,
            57,
            PAPER_HARBOR,
            mkv(95 * MINUTE),
        )
        .await;
    library.scan().await;
    library
        .call("title_set", json!({ "title_id": title_id, "locked": true }))
        .await;
    tick(&library.engine).await;
    assert_eq!(
        library.taken(),
        Vec::<String>::new(),
        "Locked: nothing searched"
    );
    let file = library.finding_file(&title_id).await;
    let added = library
        .apply(json!([{ "kind": "file.replace", "media_file_id": file }]))
        .await;
    assert_eq!(added["items"][0]["refused"], Value::Null, "{added:#}");
    tick(&library.engine).await;
    let tasks = library.call("task_list", json!({})).await;
    assert_eq!(library.taken().len(), 1, "searched past Locked: {tasks:#}");
    library.download(0, mkv(30 * MINUTE)).await;
    let held = format!("films:{PAPER_HARBOR}");
    assert_eq!(
        library.world.live().await,
        std::slice::from_ref(&held),
        "refused, the held file stays"
    );
    assert_eq!(library.taken().len(), 2, "the next Release is taken");
    library.download(1, mkv(57 * MINUTE)).await;
    let live = library.world.live().await;
    assert_eq!(live.len(), 1, "{live:?}");
    assert_ne!(live, [held], "replaced");
    let got = library
        .call("title_get", json!({ "title_id": title_id }))
        .await;
    assert_eq!(got["title"]["locked"], true, "still Locked");
    assert_eq!(library.findings(&title_id).await, Vec::<Value>::new());
}

const TIDE: &str = "Tide and Timber (2003)/Tide and Timber (2003).mkv";
const TIDE_DVD: &str = "Tide and Timber (2003)/Tide and Timber (2003) DVD.mkv";

/// Tide and Timber held, and a second, smaller video in its folder: the Unmatched tab
/// lists the second beside the held one.
async fn tide_and_timber(library: &Library) -> TitleId {
    let mut larger = mkv(131 * MINUTE);
    larger.extend(vec![0; 4096]);
    let title_id = library
        .film("Tide and Timber", 2003, 131, TIDE, larger)
        .await;
    library.write(TIDE_DVD, mkv(131 * MINUTE));
    library.scan().await;
    assert_eq!(
        library.extras().await,
        [json!([
            TIDE_DVD,
            [[TIDE, true, "1080p"], [TIDE_DVD, false, "480p"]]
        ])],
        "the second video, beside the held file"
    );
    title_id
}

fn keep(kept: &str, dropped: &str) -> Value {
    json!([{
        "kind": "file.keep",
        "keep": { "media_path_id": "films", "path": kept },
        "drop": [{ "media_path_id": "films", "path": dropped }],
    }])
}

/// #3078: Keep this on the held file of a film with a second video. With deleting on, the
/// second is deleted; with it off, it stays on disk, ignored, and no scan lists it again.
#[tokio::test(start_paused = true)]
async fn keeping_the_held_film_drops_the_second_video() {
    for deleting in [true, false] {
        let library = Library::deleting(Vec::new(), deleting);
        let title_id = tide_and_timber(&library).await;
        library.apply(keep(TIDE, TIDE_DVD)).await;
        library.scan().await;
        assert_eq!(
            library.held(&title_id).await,
            [json!(TIDE)],
            "{deleting}"
        );
        assert_eq!(library.on_disk(TIDE_DVD), !deleting, "{deleting}");
        let ignored = if deleting {
            json!(null)
        } else {
            json!([TIDE_DVD])
        };
        assert_eq!(
            library.unmatched().await,
            (Vec::new(), ignored),
            "{deleting}"
        );
    }
}

/// #3078: Keep this on the second video makes it the film's file. The held file is deleted
/// with deleting on; with it off, it stays on disk and no scan takes it in again.
#[tokio::test(start_paused = true)]
async fn keeping_the_second_video_makes_it_the_films_file() {
    for deleting in [true, false] {
        let library = Library::deleting(Vec::new(), deleting);
        let title_id = tide_and_timber(&library).await;
        library.apply(keep(TIDE_DVD, TIDE)).await;
        library.scan().await;
        assert_eq!(
            library.held(&title_id).await,
            [json!(TIDE_DVD)],
            "{deleting}"
        );
        assert_eq!(library.on_disk(TIDE), !deleting, "{deleting}");
        let ignored = if deleting {
            json!(null)
        } else {
            json!([TIDE])
        };
        assert_eq!(
            library.unmatched().await,
            (Vec::new(), ignored),
            "{deleting}"
        );
    }
}

/// #3078: a duplicate kept apart by a `not_merged` lists both files. Keep this on one side
/// takes the other Title's file out, deleted or ignored as the setting says; that Title,
/// left with no file, is removed, and the Warning closes.
#[tokio::test(start_paused = true)]
async fn keeping_one_side_of_a_not_merged_pair_removes_the_other() {
    const ONE: &str = "Evergreen Nora Quill (2017)/Evergreen Nora Quill (2017).mkv";
    const OTHER: &str = "Nora Quill - Evergreen (2017)/Nora Quill - Evergreen (2017).mkv";
    for deleting in [true, false] {
        let library = Library::deleting(Vec::new(), deleting);
        let one = (library.film("Evergreen Nora Quill", 2017, 70, ONE, mkv(70 * MINUTE))).await;
        let other =
            (library.film("Nora Quill: Evergreen", 2017, 70, OTHER, mkv(70 * MINUTE))).await;
        library.scan().await;
        let (a, b) = (one.clone(), other.clone());
        (library.world.store)
            .call(move |c| {
                warning::not_merged(
                    c,
                    &a,
                    &b,
                    (bowerbird_core::KeptApart::BothHold, "both hold files"),
                    "not merged".into(),
                )
            })
            .await
            .unwrap();
        let listed = library.call("title_list", json!({ "held": true })).await;
        let row = (listed["items"].as_array().unwrap().iter())
            .find(|row| row["title"]["id"] == json!(one))
            .unwrap();
        let files: Vec<Value> = (row["findings"][0]["files"].as_array().unwrap().iter())
            .map(|file| json!([file["path"], file["title_id"], file["resolution"]]))
            .collect();
        assert_eq!(
            files,
            [json!([ONE, one, "1080p"]), json!([OTHER, other, "1080p"])],
            "both files"
        );
        library.apply(keep(ONE, OTHER)).await;
        library.scan().await;
        assert_eq!(
            library.findings(&one).await,
            Vec::<Value>::new(),
            "{deleting}"
        );
        assert_eq!(library.held(&one).await, [json!(ONE)], "{deleting}");
        let got = library
            .call("title_get", json!({ "title_id": other }))
            .await;
        assert_eq!(got["title"]["removed"], json!(true), "{deleting}");
        assert_eq!(library.on_disk(OTHER), !deleting, "{deleting}");
        let open = (library.world.store)
            .call(|c| warning::not_merged_pairs(c))
            .await
            .unwrap();
        assert_eq!(open, Vec::new(), "{deleting}");
    }
}

const PARASITE: &str = "Parasite (2019)/Parasite (2019).mkv";

/// What happens to the second video first, the paths kept and dropped, and the refusal.
type Case<'a> = (&'a dyn Fn(&Path), &'a str, &'a str, String);

/// Keep this changes nothing unless the file to keep is there and each dropped file is another
/// copy of what it holds.
#[tokio::test(start_paused = true)]
async fn a_keep_that_could_lose_the_film_is_refused_and_changes_nothing() {
    const SPELLED: &str = "Tide and Timber (2003)/./Tide and Timber (2003).mkv";
    const NOTES: &str = "Tide and Timber (2003)/notes.txt";
    const NOT_LISTED: &str =
        "is not listed as a second video of the same film or episode; scan again";
    let remove = |second: &Path| std::fs::remove_file(second).unwrap();
    let empty = |second: &Path| std::fs::write(second, b"").unwrap();
    let symlink = |second: &Path| {
        std::fs::remove_file(second).unwrap();
        let held = second.with_file_name("Tide and Timber (2003).mkv");
        std::os::unix::fs::symlink(held, second).unwrap();
    };
    let outside = |second: &Path| {
        let films = second.ancestors().nth(2).unwrap();
        let elsewhere = films.with_file_name("elsewhere.mkv");
        std::fs::rename(second, &elsewhere).unwrap();
        std::os::unix::fs::symlink(elsewhere, second).unwrap();
    };
    let hard_link = |second: &Path| {
        std::fs::remove_file(second).unwrap();
        let held = second.with_file_name("Tide and Timber (2003).mkv");
        std::fs::hard_link(held, second).unwrap();
    };
    let nothing = |_: &Path| {};
    let one_file = format!("{TIDE_DVD} and {TIDE} are one file");
    let cases: [Case; 9] = [
        (
            &remove,
            TIDE_DVD,
            TIDE,
            format!("{TIDE_DVD} is not on disk"),
        ),
        (
            &empty,
            TIDE_DVD,
            TIDE,
            format!("{TIDE_DVD} is empty"),
        ),
        (&symlink, TIDE_DVD, TIDE, one_file.clone()),
        (
            &outside,
            TIDE_DVD,
            TIDE,
            format!("{TIDE_DVD} leads out of its Media path"),
        ),
        (&hard_link, TIDE_DVD, TIDE, one_file),
        (
            &nothing,
            SPELLED,
            TIDE,
            format!("{SPELLED} and {TIDE} are one file"),
        ),
        (&nothing, NOTES, TIDE, format!("{NOTES} {NOT_LISTED}")),
        (&nothing, TIDE, NOTES, format!("{NOTES} {NOT_LISTED}")),
        (
            &nothing,
            TIDE,
            PARASITE,
            format!("{PARASITE} is not the same film or episode"),
        ),
    ];
    for (change, kept, dropped, why) in cases {
        for deleting in [true, false] {
            let library = Library::deleting(Vec::new(), deleting);
            let other = (library.film("Parasite", 2019, 132, PARASITE, mkv(132 * MINUTE))).await;
            let title_id = tide_and_timber(&library).await;
            library.write(NOTES, b"mine".to_vec());
            change(&library.world.path("films").join(TIDE_DVD));
            let added = library.apply(keep(kept, dropped)).await;
            let refused = added["items"][0]["refused"].to_string();
            assert!(refused.contains(&why), "{why}: {added:#}");
            assert_eq!(library.held(&title_id).await, [json!(TIDE)], "{why}");
            assert_eq!(library.held(&other).await, [json!(PARASITE)], "{why}");
            for path in [TIDE, NOTES, PARASITE] {
                assert!(library.on_disk(path), "{why}: {path}");
            }
        }
    }
}

/// The file to keep goes after the Task was planned: the Task fails and the held file stays.
#[tokio::test(start_paused = true)]
async fn a_keep_checks_the_file_again_when_its_task_runs() {
    let library = Library::deleting(Vec::new(), true);
    let title_id = tide_and_timber(&library).await;
    let changes = json!({ "changes": keep(TIDE_DVD, TIDE) });
    let added = library.call("task_add", changes).await;
    assert_eq!(added["items"][0]["refused"], Value::Null, "{added:#}");
    std::fs::remove_file(library.world.path("films").join(TIDE_DVD)).unwrap();
    library.engine.run_tasks().await;
    assert_eq!(library.held(&title_id).await, [json!(TIDE)]);
    assert!(library.on_disk(TIDE));
}

/// Invariant 7: with deleting on, Shadow refuses a keep, and one queued while Active fails when
/// it runs after a restart in Shadow. Both files stay.
#[tokio::test(start_paused = true)]
async fn in_shadow_a_keep_that_deletes_files_is_refused() {
    let mut library = Library::deleting(Vec::new(), true);
    let title_id = tide_and_timber(&library).await;
    let changes = json!({ "changes": keep(TIDE, TIDE_DVD) });
    let queued = library.call("task_add", changes).await;
    assert_eq!(queued["items"][0]["refused"], Value::Null, "{queued:#}");

    library.restart_in_shadow();
    library.engine.run_tasks().await;
    let tasks = library.call("task_list", json!({})).await;
    assert!(
        tasks.to_string().contains("Shadow deletes no files"),
        "the queued keep ran and failed: {tasks:#}"
    );
    let added = library.apply(keep(TIDE, TIDE_DVD)).await;
    let refused = added["items"][0]["refused"].to_string();
    assert!(refused.contains("Shadow deletes no files"), "{added:#}");

    assert_eq!(library.held(&title_id).await, [json!(TIDE)]);
    assert!(library.on_disk(TIDE) && library.on_disk(TIDE_DVD));
}

/// A film held as cd1 and cd2: keeping one never drops the other.
#[tokio::test(start_paused = true)]
async fn keeping_one_piece_of_a_film_never_drops_another() {
    const ONE: &str = "12 Angry Men (1957)/12 Angry Men (1957) - cd1.mkv";
    const TWO: &str = "12 Angry Men (1957)/12 Angry Men (1957) - cd2.mkv";
    let library = Library::deleting(Vec::new(), true);
    let title_id = (library.film("12 Angry Men", 1957, 96, ONE, mkv(48 * MINUTE))).await;
    library.write(TWO, mkv(48 * MINUTE));
    library.scan().await;
    assert_eq!(library.held(&title_id).await.len(), 2, "both pieces held");
    let added = library.apply(keep(ONE, TWO)).await;
    let refused = added["items"][0]["refused"].to_string();
    assert!(refused.contains("is a piece of the same film"), "{added:#}");
    assert!(library.on_disk(ONE) && library.on_disk(TWO));
}
