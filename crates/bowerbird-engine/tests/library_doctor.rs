//! Library Doctor. `title_list` serves each held Title's findings, from the checks a
//! scan and Verify already make; `file.ignore` sets a file's aside and `file.replace` fetches
//! another Release for it by a person's hand. Real scans, real Matroska headers and the real
//! Placer over a temp folder.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(
    clippy::disallowed_methods,
    reason = "tests lay out their own download and library files"
)]

use crate::common;

use std::ops::Deref;
use std::path::Path;
use std::sync::Arc;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{MediaPathId, TitleId};
use bowerbird_core::plugin::{ClientDownloadId, DownloadFile};
use bowerbird_core::{Mode, PartState, Release};
use bowerbird_library::placer::FilePlacer;
use bowerbird_titles::warning;
use common::{Rig, World, hd, release_gb};
use serde_json::{Value, json};

const MINUTE: u32 = 60;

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

struct Library(Rig);

impl Deref for Library {
    type Target = Rig;

    fn deref(&self) -> &Rig {
        &self.0
    }
}

impl Library {
    /// A Tracker finding `releases`, a 1080p Profile `hd`.
    fn new(releases: Vec<Release>) -> Self {
        Self::deleting(releases, true)
    }

    /// As [`Self::new`], with `storage.delete_files_of_removed_titles` as given.
    fn deleting(releases: Vec<Release>, delete_files: bool) -> Self {
        Self::on(FakeFeed::finding(releases), delete_files)
    }

    fn on(tracker: Arc<FakeFeed>, delete_files: bool) -> Self {
        let mut world = World::new();
        world.storage.delete_files_of_removed_titles = delete_files;
        Self(Rig::with(world, hd(), |plugins| {
            plugins.indexers = common::indexers(vec![("tracker", tracker)]);
            plugins.container_reader = Arc::new(bowerbird_media_reader::HeaderReader);
            plugins.placer = Arc::new(FilePlacer);
        }))
    }

    /// A restart in Shadow, over the same store and files.
    fn restart_in_shadow(&mut self) {
        self.0.world.mode = Mode::Shadow;
        self.0.restart();
    }

    fn on_disk(&self, relative: &str) -> bool {
        self.path("films").join(relative).exists()
    }

    /// The files the one `title.deduplicated` Event says were deleted.
    async fn deleted_files(&self) -> Value {
        let files: String = (self.store)
            .call(|c| {
                let sql =
                    "SELECT json_extract(payload, '$.files') FROM event WHERE name = 'title.deduplicated'";
                Ok(c.query_row(sql, [], |row| row.get(0))?)
            })
            .await
            .unwrap();
        serde_json::from_str(&files).unwrap()
    }

    /// The Title's live files, by path.
    async fn held(&self, title_id: &TitleId) -> Vec<Value> {
        let got = self
            .call("title_read", json!({ "title_id": title_id }))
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
        let path = self.path("films").join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, video).unwrap();
    }

    async fn scan(&self) {
        let scanned = self.engine.scan_library().await.unwrap().unwrap();
        let films = &scanned.media_paths[&MediaPathId::new("films")];
        assert_eq!(films.refused, None, "{scanned:#?}");
        self.tick().await;
    }

    /// As the app serves it, with the Library's own operations.
    async fn call(&self, operation: &str, input: Value) -> Value {
        let mut registry = self.registry();
        bowerbird_library::register(
            &mut registry,
            &self.store,
            &self.bus,
            &self.live_library,
            &self.profiles,
            self.engine.library_scan(),
            &Default::default(),
            &bowerbird_titles::testing::no_remove_refused(),
            &self.engine.facts_of(),
        )
        .unwrap();
        common::call(&registry, operation, input).await
    }

    /// The Title's findings as `title_list` serves them, whole.
    async fn found(&self, title_id: &TitleId) -> Vec<Value> {
        let listed = self.call("title_list", json!({ "held": true })).await;
        let row = (listed["items"].as_array().unwrap().iter())
            .find(|row| row["title"]["id"] == json!(title_id))
            .unwrap_or_else(|| panic!("{title_id} not listed: {listed:#}"));
        row["findings"].as_array().unwrap().clone()
    }

    /// Each finding's kind, minutes found and listed, the reason or the other Title, and
    /// whether ignored.
    async fn findings(&self, title_id: &TitleId) -> Vec<Value> {
        (self.found(title_id).await.iter())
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
        self.found(title_id).await[0]["media_file_id"].clone()
    }

    /// Queues `changes` and runs the queue to its end.
    async fn apply(&self, changes: Value) -> Value {
        let added = self
            .call("task_add", json!({ "changes": changes, "search": true }))
            .await;
        self.engine.run_tasks().await;
        added
    }

    /// The Download of the `index`th Release taken completes with `video`.
    async fn download(&self, index: usize, video: Vec<u8>) {
        self.tick().await;
        let taken = self.client.added()[index].clone();
        let path = (self.path("downloads").join(&taken.name)).join(format!("{}.mkv", taken.name));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, video).unwrap();
        let id = ClientDownloadId::new(format!("fake-{}", index + 1));
        let bytes = taken.bytes.unwrap();
        self.client
            .complete(&id, vec![DownloadFile { path, bytes }]);
        self.tick().await;
    }
}

const HARBOR: &str = "Harbor of Glass (2019)/Harbor of Glass (2019).mkv";
const PAPER_HARBOR: &str = "Nora Quill - Paper Harbor (2018)/Nora Quill - Paper Harbor (2018).mkv";

/// A film file holding 20 of its 120 minutes reads short, and one holding 95 for the 60 listed
/// long. Kingdom of Heaven's Director's Cut runs a third over its listed time: an extended cut, no finding.
/// An episode listed at 60 minutes holds 25: a source lists a show's usual time for an episode
/// it has no time for, and the store cannot tell which, so no episode is judged short or long
/// (8.1). A short film is not valid video: its headers do not parse at two scans in a row (8.1).
#[tokio::test(start_paused = true)]
async fn a_scan_reads_a_film_short_long_or_unreadable_and_no_episode() {
    let library = Library::new(Vec::new());
    let mut films = Vec::new();
    for (name, year, listed, path, held, reads) in [
        ("Harbor of Glass", 2019, 120, HARBOR, 20, Some("short")),
        (
            "Nora Quill: Paper Harbor",
            2018,
            60,
            PAPER_HARBOR,
            95,
            Some("long"),
        ),
        (
            "Kingdom of Heaven",
            2005,
            144,
            "Kingdom of Heaven (2005)/Kingdom of Heaven (2005).mkv",
            194,
            None,
        ),
    ] {
        let video = mkv(held * MINUTE);
        let title_id = library.film(name, year, listed, path, video).await;
        let finding = reads.map(|reads| json!([reads, held, listed, null, null, false]));
        films.push((name, title_id, finding));
    }
    let lantern_street = library
        .matched_show("Lantern Street", 2014, "hd", &[(4, 6)], Some(60))
        .await;
    library.write(
        "Lantern Street (2014)/Season 04/Lantern Street - S04E06 - The Long Night.mkv",
        mkv(25 * MINUTE),
    );
    films.push(("Lantern Street", lantern_street.title.id, None));
    let paper_boats = library
        .film(
            "Paper Boats",
            1938,
            8,
            "Paper Boats (1938)/Paper Boats (1938).mkv",
            b"\x1a\x45\xdf\xa3 not a video".repeat(64),
        )
        .await;

    library.scan().await;
    for (name, title_id, finding) in &films {
        let expected: Vec<Value> = finding.iter().cloned().collect();
        assert_eq!(library.findings(title_id).await, expected, "{name}");
    }

    library.scan().await;
    assert_eq!(
        library.findings(&paper_boats).await,
        [json!(["unreadable", null, null, "unreadable", null, false])],
        "the second scan"
    );
}

/// Ignore is stored: the finding stays ignored after the next scan, and returns after Unignore.
#[tokio::test(start_paused = true)]
async fn an_ignored_finding_stays_ignored_after_the_next_scan_and_returns_after_unignore() {
    let library = Library::new(Vec::new());
    let title_id = (library.film("Harbor of Glass", 2019, 120, HARBOR, mkv(20 * MINUTE))).await;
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
/// the Profile's Level. A new file 35 minutes long, far from both the held 95 and the listed
/// 60, is refused (5.42) and the held file stays; the next Release's 60 minutes replaces it.
/// The Title stays Locked.
#[tokio::test(start_paused = true)]
async fn replace_on_a_locked_title_places_only_a_file_that_passes_the_checks() {
    let library = Library::new(vec![
        release_gb("Nora.Quill.Paper.Harbor.2018.1080p.WEB-DL-AAA", 4),
        release_gb("Nora.Quill.Paper.Harbor.2018.1080p.WEB-DL-BBB", 4),
    ]);
    let title_id = library
        .film(
            "Nora Quill: Paper Harbor",
            2018,
            60,
            PAPER_HARBOR,
            mkv(95 * MINUTE),
        )
        .await;
    library.scan().await;
    library
        .call(
            "title_update",
            json!({ "title_id": title_id, "locked": true }),
        )
        .await;
    library.tick().await;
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
    library.tick().await;
    let tasks = library.call("task_list", json!({})).await;
    assert_eq!(library.taken().len(), 1, "searched past Locked: {tasks:#}");
    library.download(0, mkv(35 * MINUTE)).await;
    let held = format!("films:{PAPER_HARBOR}");
    assert_eq!(
        library.live().await,
        std::slice::from_ref(&held),
        "refused, the held file stays"
    );
    assert_eq!(library.taken().len(), 2, "the next release is taken");
    library.download(1, mkv(60 * MINUTE)).await;
    let live = library.live().await;
    assert_eq!(live.len(), 1, "{live:?}");
    assert_ne!(live, [held], "replaced");
    let got = library
        .call("title_read", json!({ "title_id": title_id }))
        .await;
    assert_eq!(got["title"]["locked"], true, "still Locked");
    assert_eq!(library.findings(&title_id).await, Vec::<Value>::new());
}

/// Replace with its searches off: the file counts as missing and nothing is searched for days; a
/// Feed's Release takes its place.
#[tokio::test(start_paused = true)]
async fn replace_with_its_searches_off_waits_for_a_feed() {
    let better = release_gb("Nora.Quill.Paper.Harbor.2018.1080p.WEB-DL-AAA", 4);
    let feed = FakeFeed::finding(vec![better.clone()]);
    let library = Library::on(feed.clone(), true);
    let name = "Nora Quill: Paper Harbor";
    let video = mkv(95 * MINUTE);
    let title_id = library.film(name, 2018, 60, PAPER_HARBOR, video).await;
    library.scan().await;
    let file = library.finding_file(&title_id).await;
    let start = common::now();
    library.engine.follow(start).await;
    let changes = json!([{ "kind": "file.replace", "media_file_id": file }]);
    let off = json!({ "changes": changes, "search": false });
    library.call("task_add", off).await;
    library.engine.run_tasks().await;
    for at in (0..2 * common::DAY).step_by(common::LOOK) {
        library.pace(start + at).await;
    }
    assert_eq!(feed.searches(), 0, "two days");
    feed.publish([better]);
    library.run(start + 2 * common::DAY).await;
    library.tick().await;
    assert_eq!(library.taken().len(), 1, "from the feed");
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
            [[TIDE, true, "1080p"], [TIDE_DVD, false, "1080p"]]
        ])],
        "the second video, beside the held file"
    );
    title_id
}

fn keep(kept: &str, dropped: &str, deletes_files: bool) -> Value {
    json!([{
        "kind": "file.keep",
        "keep": { "media_path_id": "films", "path": kept },
        "drop": [{ "media_path_id": "films", "path": dropped }],
        "deletes_files": deletes_files,
    }])
}

/// Keep this on the held file of a film with a second video, or on the second. With
/// deleting on, the other is deleted; with it off, it stays on disk, ignored, and no scan
/// takes it in again.
#[tokio::test(start_paused = true)]
async fn keeping_one_of_two_videos_makes_it_the_films_file_and_drops_the_other() {
    for (kept, dropped) in [(TIDE, TIDE_DVD), (TIDE_DVD, TIDE)] {
        for deleting in [true, false] {
            let why = format!("{kept}, deleting: {deleting}");
            let library = Library::deleting(Vec::new(), deleting);
            let title_id = tide_and_timber(&library).await;
            library.apply(keep(kept, dropped, deleting)).await;
            let got = library
                .call("title_read", json!({ "title_id": title_id }))
                .await;
            let resolution = &got["media_files"][0]["quality"]["resolution"];
            assert_eq!(resolution, "1080p", "read when kept, {why}: {got:#}");
            library.scan().await;
            assert_eq!(library.held(&title_id).await, [json!(kept)], "{why}");
            assert_eq!(library.on_disk(dropped), !deleting, "{why}");
            let deleted = if deleting {
                json!([library.path("films").join(dropped)])
            } else {
                json!([])
            };
            assert_eq!(library.deleted_files().await, deleted, "{why}");
            let ignored = if deleting {
                json!(null)
            } else {
                json!([dropped])
            };
            assert_eq!(library.unmatched().await, (Vec::new(), ignored), "{why}");
        }
    }
}

/// Two Titles for one stand-up special, kept apart by a `not_merged`: each reads `duplicate`
/// naming the other, and lists both files. Keep this on one side takes the other Title's file
/// out, deleted or ignored as the setting says; that Title, left with no file, is removed, and
/// the Warning closes.
#[tokio::test(start_paused = true)]
async fn a_not_merged_pair_reads_duplicate_until_one_side_is_kept() {
    const ONE: &str = "Evergreen Nora Quill (2017)/Evergreen Nora Quill (2017).mkv";
    const OTHER: &str = "Nora Quill - Evergreen (2017)/Nora Quill - Evergreen (2017).mkv";
    for deleting in [true, false] {
        let library = Library::deleting(Vec::new(), deleting);
        let one = (library.film("Evergreen Nora Quill", 2017, 70, ONE, mkv(70 * MINUTE))).await;
        let other =
            (library.film("Nora Quill: Evergreen", 2017, 70, OTHER, mkv(70 * MINUTE))).await;
        library.scan().await;
        let (a, b) = (one.clone(), other.clone());
        (library.store)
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
        for (title_id, names) in [
            (&one, "Nora Quill: Evergreen 2017"),
            (&other, "Evergreen Nora Quill 2017"),
        ] {
            let duplicate = json!(["duplicate", null, null, null, names, false]);
            let findings = library.findings(title_id).await;
            assert_eq!(findings, [duplicate], "deleting: {deleting}");
        }
        let found = library.found(&one).await;
        let files: Vec<Value> = (found[0]["files"].as_array().unwrap().iter())
            .map(|file| json!([file["path"], file["title_id"], file["resolution"]]))
            .collect();
        assert_eq!(
            files,
            [json!([ONE, one, "1080p"]), json!([OTHER, other, "1080p"])],
            "both files, deleting: {deleting}"
        );

        library.apply(keep(ONE, OTHER, deleting)).await;
        library.scan().await;
        let why = format!("kept one, deleting: {deleting}");
        assert_eq!(library.findings(&one).await, Vec::<Value>::new(), "{why}");
        assert_eq!(library.held(&one).await, [json!(ONE)], "{why}");
        let got = library
            .call("title_read", json!({ "title_id": other }))
            .await;
        assert_eq!(got["title"]["removed"], json!(true), "{why}");
        assert_eq!(library.on_disk(OTHER), !deleting, "{why}");
        let open = (library.store)
            .call(|c| warning::not_merged_pairs(c))
            .await
            .unwrap();
        assert_eq!(open, Vec::new(), "{why}");
    }
}

const PARASITE: &str = "Parasite (2019)/Parasite (2019).mkv";

/// What happens to the second video first, the paths kept and dropped, and the refusal.
type Case<'a> = (&'a dyn Fn(&Path), &'a str, &'a str, String);

/// The disk is not asked to confirm the kept file: a folder that cannot be opened stands in for a
/// disk that never does. One that refuses the delete fails the Keep this: its Task says why, the
/// held file is still the one held, and the other stays listed.
#[tokio::test(start_paused = true)]
async fn a_keep_deletes_on_any_disk_or_changes_nothing() {
    use std::os::unix::fs::PermissionsExt;
    for (refusing, mode) in [(false, 0o300), (true, 0o555)] {
        let library = Library::deleting(Vec::new(), true);
        let title_id = tide_and_timber(&library).await;
        // The kept file is the larger one, which a folder's film is taken to be.
        let mut larger = mkv(131 * MINUTE);
        larger.extend(vec![0; 8192]);
        library.write(TIDE_DVD, larger);
        library.scan().await;
        let folder = library.path("films").join(TIDE_DVD);
        let folder = folder.parent().unwrap();
        let set = |mode| std::fs::set_permissions(folder, PermissionsExt::from_mode(mode)).unwrap();
        set(mode);
        library.apply(keep(TIDE_DVD, TIDE, true)).await;
        set(0o755);
        let held = if refusing { TIDE } else { TIDE_DVD };
        assert_eq!(library.held(&title_id).await, [json!(held)]);
        assert!(library.on_disk(TIDE_DVD));
        assert_eq!(library.on_disk(TIDE), refusing);
        assert_eq!(library.extras().await.len(), usize::from(refusing));
        if !refusing {
            let file = json!([library.path("films").join(TIDE)]);
            assert_eq!(library.deleted_files().await, file);
        }
        let said = library.call("task_list", json!({})).await.to_string();
        assert_eq!(said.contains("no_permission"), refusing, "{said}");
        library.scan().await;
        assert_eq!(library.extras().await.len(), usize::from(refusing));
    }
}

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
        (&empty, TIDE_DVD, TIDE, format!("{TIDE_DVD} is empty")),
        (&symlink, TIDE_DVD, TIDE, one_file.clone()),
        (
            &outside,
            TIDE_DVD,
            TIDE,
            format!("{TIDE_DVD} leads out of its media path"),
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
            change(&library.path("films").join(TIDE_DVD));
            let added = library.apply(keep(kept, dropped, deleting)).await;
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
    let changes = json!({ "changes": keep(TIDE_DVD, TIDE, true) });
    let added = library.call("task_add", changes).await;
    assert_eq!(added["items"][0]["refused"], Value::Null, "{added:#}");
    std::fs::remove_file(library.path("films").join(TIDE_DVD)).unwrap();
    library.engine.run_tasks().await;
    assert_eq!(library.held(&title_id).await, [json!(TIDE)]);
    assert!(library.on_disk(TIDE));
}

/// Deleting is switched after the Task was planned: the Task fails, both files stay, and the
/// same one is held.
#[tokio::test(start_paused = true)]
async fn a_keep_fails_when_deleting_changed_since_its_plan() {
    for planned in [false, true] {
        let mut library = Library::deleting(Vec::new(), planned);
        let title_id = tide_and_timber(&library).await;
        let changes = json!({ "changes": keep(TIDE_DVD, TIDE, planned) });
        let added = library.call("task_add", changes).await;
        assert_eq!(added["items"][0]["deletes_files"], planned, "{added:#}");

        library.0.world.storage.delete_files_of_removed_titles = !planned;
        library.0.restart();
        library.engine.run_tasks().await;
        assert!(library.on_disk(TIDE), "planned {planned}: deleted");
        assert!(library.on_disk(TIDE_DVD), "planned {planned}");
        assert_eq!(library.held(&title_id).await, [json!(TIDE)], "{planned}");
        let tasks = library.call("task_list", json!({})).await;
        assert!(
            tasks
                .to_string()
                .contains("since the plan; nothing removed"),
            "planned {planned}: {tasks:#}"
        );
    }
}

/// A removal and a keep planned while their files would stay, then sent without that plan's
/// `deletes_files`, or with it once deleting is on: refused, queued never, both files stay. Sent
/// with what a new plan says they are queued, and the stored change is the one before.
#[tokio::test(start_paused = true)]
async fn a_task_that_deletes_is_queued_only_with_what_its_plan_said() {
    let mut library = Library::deleting(Vec::new(), false);
    let title_id = tide_and_timber(&library).await;
    let removal = json!([{ "kind": "title.remove", "title_id": title_id }]);
    let keeping = keep(TIDE, TIDE_DVD, false);
    let mut plans = Vec::new();
    for changes in [&removal, &keeping] {
        let planned = library
            .call("task_add", json!({ "changes": changes, "plan": true }))
            .await;
        assert_eq!(planned["items"][0]["deletes_files"], false, "{planned:#}");
        plans.push(planned["items"][0]["deletes_files"].clone());
    }

    library.0.world.storage.delete_files_of_removed_titles = true;
    library.0.restart();
    for (changes, planned) in [removal, keeping].into_iter().zip(plans) {
        for shown in [Value::Null, planned] {
            let mut change = changes.clone();
            change[0]["deletes_files"] = shown.clone();
            let added = library.apply(change).await;
            let item = &added["items"][0];
            assert!(item["refused"].is_string(), "{shown}: {added:#}");
            assert_eq!(item["task_ids"], json!([]), "{shown}: {added:#}");
            assert!(library.on_disk(TIDE) && library.on_disk(TIDE_DVD));
        }
    }
    assert_eq!(library.held(&title_id).await, [json!(TIDE)]);

    library.apply(keep(TIDE, TIDE_DVD, true)).await;
    assert!(library.on_disk(TIDE) && !library.on_disk(TIDE_DVD));
    let tasks = library.call("task_list", json!({})).await;
    let change = &tasks["items"][0]["change"];
    assert_eq!(change["kind"], "file.keep", "{tasks:#}");
    assert_eq!(change.get("deletes_files"), None, "{tasks:#}");
}

/// Invariant 7: with deleting on, Shadow refuses a keep, and one queued while Active fails when
/// it runs after a restart in Shadow. Both files stay.
#[tokio::test(start_paused = true)]
async fn in_shadow_a_keep_that_deletes_files_is_refused() {
    let mut library = Library::deleting(Vec::new(), true);
    let title_id = tide_and_timber(&library).await;
    let changes = json!({ "changes": keep(TIDE, TIDE_DVD, true) });
    let queued = library.call("task_add", changes).await;
    assert_eq!(queued["items"][0]["refused"], Value::Null, "{queued:#}");

    library.restart_in_shadow();
    library.engine.run_tasks().await;
    let tasks = library.call("task_list", json!({})).await;
    assert!(
        tasks.to_string().contains("Shadow deletes no files"),
        "the queued keep ran and failed: {tasks:#}"
    );
    let added = library.apply(keep(TIDE, TIDE_DVD, true)).await;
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
    let added = library.apply(keep(ONE, TWO, true)).await;
    let refused = added["items"][0]["refused"].to_string();
    assert!(refused.contains("is a piece of the same film"), "{added:#}");
    assert!(library.on_disk(ONE) && library.on_disk(TWO));
}
