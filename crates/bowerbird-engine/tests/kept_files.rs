//! A Title removed with its file left on disk, then asked for again, adopts that file
//! at once; a stranger's file at the same name is still refused. A Title a Want is
//! matched to adopts it too. The real Placer and real scans over a temp folder.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(
    clippy::disallowed_methods,
    reason = "tests lay out their own download and library files"
)]

mod common;

use std::io::{Read, Write};
use std::ops::Deref;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{MediaPathId, TitleId};
use bowerbird_core::plugin::{
    ClientDownloadId, DownloadFile, MetadataSource, PartMetadata, ReleaseDates, TitleMetadata,
};
use bowerbird_core::{ExternalIds, Kind, LibraryPath, PartState, Registry};
use bowerbird_files::placer::FilePlacer;
use bowerbird_library::{media_file, media_path_storage};
use bowerbird_wants::want;
use common::{ChangingSource, GB, Rig, World, now, release_gb};
use serde_json::{Value, json};

const MINUTE: i64 = 60;
const PLACED: &str = "Moss Lane (2019)/Season 01/Moss Lane - S01E01 [WEBDL-1080p].mkv";
/// Below the Level's target.
const FIRST: &str = "Moss.Lane.S01E01.1080p.WEB-DL-GROUP";
/// [`FIRST`] from another group.
const AGAIN: &str = "Moss.Lane.S01E01.1080p.WEB-DL-THIRD";
/// On target at the same Level: it betters [`FIRST`] and takes its file's name.
const ON_TARGET: &str = "Moss.Lane.S01E01.1080p.WEB-DL-ELITE";

/// One 1080p Level, 1 to 10 GB an hour, 5 on target.
fn top() -> Value {
    json!({"top": {
        "levels": [{ "resolution": "1080p", "min": "1GB/h", "max": "10GB/h",
                     "target": "5GB/h" }],
    }})
}

/// A sparse video of `gb` GB starting `mark`: a Level measures a placed file's size.
fn write(path: &Path, mark: &str, gb: u64) {
    let file = std::fs::File::create(path).unwrap();
    (&file).write_all(mark.as_bytes()).unwrap();
    file.set_len(gb * GB).unwrap();
}

/// One test at a time: each copies videos of several GB, in full where the disk shares no
/// blocks, and together they fill CI's. Why this file is its own program too.
static DISK: Mutex<()> = Mutex::new(());

struct Harness {
    rig: Rig,
    indexer: Arc<FakeFeed>,
    source: Arc<ChangingSource>,
    registry: Registry,
    now: i64,
    title_id: Option<TitleId>,
    /// Last: the World deletes its files first.
    _disk: MutexGuard<'static, ()>,
}

impl Deref for Harness {
    type Target = Rig;

    fn deref(&self) -> &Rig {
        &self.rig
    }
}

impl Harness {
    fn new() -> Self {
        let disk = DISK.lock().unwrap_or_else(PoisonError::into_inner);
        let mut world = World::new();
        let indexer = FakeFeed::new(true);
        let source = Arc::new(ChangingSource::default());
        world.storage.delete_files_of_removed_titles = false;
        let rig = Rig::with(world, top(), |plugins| {
            plugins.indexers = common::indexers(vec![("tracker", indexer.clone())]);
            plugins.placer = Arc::new(FilePlacer);
            plugins.metadata_source = source.clone();
        });
        let registry = rig.registry();
        Self {
            rig,
            indexer,
            source,
            registry,
            now: now(),
            title_id: None,
            _disk: disk,
        }
    }

    async fn call(&self, name: &str, input: Value) -> Value {
        common::call(&self.registry, name, input).await
    }

    async fn tick(&self) {
        for _ in 0..3 {
            self.engine.tick_at(self.now).await.unwrap();
        }
    }

    /// `name` of `gb` GB appears in the Feed; if it is taken, its Download completes with
    /// one video that size, starting `mark`.
    async fn feed(&mut self, name: &str, gb: u64, mark: &str) {
        let before = self.client.added().len();
        self.indexer.publish([release_gb(name, gb)]);
        self.now += 16 * MINUTE;
        self.engine.follow(self.now).await;
        self.tick().await;
        let added = self.client.added().len();
        if added == before {
            return;
        }
        let file = self.path(format!("downloads/{name}/{name}.mkv"));
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        write(&file, mark, gb);
        let files = vec![DownloadFile {
            path: file,
            bytes: gb * GB,
        }];
        let id = ClientDownloadId::new(format!("fake-{added}"));
        self.client.complete(&id, files);
        self.tick().await;
    }

    /// The mark the file at `relative` in `films` starts with.
    fn on_disk(&self, relative: &str) -> String {
        let mut start = [0; 64];
        let path = self.path("films").join(relative);
        let read = std::fs::File::open(&path)
            .unwrap()
            .read(&mut start)
            .unwrap();
        let start = &start[..read];
        let end = start.iter().position(|&b| b == 0).unwrap_or(start.len());
        String::from_utf8(start[..end].to_vec()).unwrap()
    }

    async fn state(&self) -> PartState {
        let title_id = self.title_id.clone().unwrap();
        let parts = self.store.call(move |c| want::parts(c, &title_id));
        parts.await.unwrap()[0].state
    }

    /// `library_unmatched`'s paths and reasons.
    async fn unmatched(&self) -> Vec<(String, String)> {
        self.store
            .call(|c| {
                let mut statement = c.prepare(
                    "SELECT path, json_extract(body, '$.reason') FROM library_unmatched",
                )?;
                let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
                Ok(rows.collect::<Result<Vec<_>, _>>()?)
            })
            .await
            .unwrap()
    }

    /// Moss Lane's S01E01 placed from [`FIRST`], then the Title removed with the file left
    /// on disk as a removal that deleted nothing leaves it (the Guard kept it, or deleting
    /// failed): its row gone, its Part skipped. A scan then lists the file `removed`.
    async fn removed_with_its_file_kept(&mut self) {
        self.engine.follow(self.now).await;
        let want = self
            .matched_show("Moss Lane", 2019, "top", &[(1, 1)], Some(60))
            .await;
        let title_id = want.title.id.clone();
        self.title_id = Some(title_id.clone());
        self.feed(FIRST, 2, "the first copy").await;
        assert_eq!(self.on_disk(PLACED), "the first copy", "placed");
        self.remove_keeping_the_file().await;
    }

    /// The Title removed as [`Self::removed_with_its_file_kept`] says.
    async fn remove_keeping_the_file(&mut self) {
        let title_id = self.title_id.clone().unwrap();
        self.call(
            "title_delete",
            json!({"title_id": title_id, "deletes_files": false}),
        )
        .await;
        let id = title_id.clone();
        self.store
            .call(move |c| {
                let films = MediaPathId::new("films");
                media_file::mark_gone(c, &films, &[LibraryPath::new(PLACED)])?;
                for part in want::parts(c, &id)? {
                    want::set_part_state(c, &part.id, PartState::Skipped)?;
                }
                Ok(())
            })
            .await
            .unwrap();
        self.engine.scan_library().await.unwrap().unwrap();
        let listed = [(PLACED.to_owned(), "removed".to_owned())];
        assert_eq!(self.unmatched().await, listed, "listed as removed");
    }

    async fn ask_again(&self) {
        let asked = json!({"kind": "show", "name": "Moss Lane", "year": 2019,
                           "profile_id": "top"});
        self.call("title_create", asked).await;
    }
}

/// A removed Title's kept file is counted by no scan, yet listed `removed`; a file nothing
/// recognizes still counts. Asked for again, the kept file is the Title's at once, with no
/// scan: its Part is held and another copy in the Feed is not fetched. An on-target Release then
/// replaces it under its name; the Part never needs help.
#[tokio::test(start_paused = true)]
async fn a_removed_title_asked_again_adopts_its_kept_file_and_a_better_one_replaces_it() {
    let mut h = Harness::new();
    h.removed_with_its_file_kept().await;
    let removed = (PLACED.to_owned(), "removed".to_owned());

    let scanned = h.engine.scan_library().await.unwrap().unwrap();
    let films = &scanned.media_paths[&MediaPathId::new("films")];
    assert_eq!((films.known, films.unmatched), (0, 0), "removed");
    assert_eq!(
        h.unmatched().await,
        std::slice::from_ref(&removed),
        "removed"
    );

    let stray = "Stray Clip.mkv";
    write(&h.path("films").join(stray), "nothing recognizes this", 2);
    let scanned = h.engine.scan_library().await.unwrap().unwrap();
    let films = &scanned.media_paths[&MediaPathId::new("films")];
    assert_eq!(films.unmatched, 1, "a stray file");
    assert!(h.unmatched().await.contains(&removed), "a stray file");

    h.ask_again().await;
    let held = [format!("films:{PLACED}")];
    assert_eq!(h.state().await, PartState::Available, "asked again");
    assert_eq!(h.live().await, held, "asked again");
    let unmatched = h.unmatched().await.into_iter().map(|(path, _)| path);
    assert_eq!(unmatched.collect::<Vec<_>>(), [stray], "asked again");

    h.feed(AGAIN, 2, "another copy").await;
    assert_eq!(h.taken(), [FIRST], "another copy: nothing fetched");

    h.feed(ON_TARGET, 5, "on target").await;
    assert_eq!(h.taken(), [FIRST, ON_TARGET], "on target");
    assert_eq!(h.on_disk(PLACED), "on target");
    assert_eq!(h.state().await, PartState::Available, "on target");
    assert_eq!(h.live().await, held, "on target");
}

/// Another file put at the kept file's path since is a stranger's: it is not adopted, and
/// the Guard refuses to place over it.
#[tokio::test(start_paused = true)]
async fn a_strangers_file_at_the_kept_files_path_is_neither_adopted_nor_replaced() {
    let mut h = Harness::new();
    h.removed_with_its_file_kept().await;
    write(&h.path("films").join(PLACED), "a person's own video", 3);

    h.ask_again().await;
    assert_eq!(h.state().await, PartState::Missing, "asked again");
    assert_eq!(h.live().await, Vec::<String>::new(), "asked again");

    h.feed(AGAIN, 2, "the first copy again").await;
    assert_eq!(h.taken(), [FIRST, AGAIN], "fed");
    assert_eq!(h.on_disk(PLACED), "a person's own video");
    assert_eq!(h.state().await, PartState::Missing, "fed");
    let refused = h.store.call(|c| {
        let reason = c.query_row(
            "SELECT json_extract(body, '$.reason') FROM step_result
             WHERE json_extract(body, '$.step') = 'guard'",
            [],
            |row| row.get::<_, String>(0),
        );
        Ok(reason?)
    });
    let refused = refused.await.unwrap();
    assert!(
        refused.ends_with("is not this title's file; move it, then retry"),
        "{refused}"
    );
}

impl Harness {
    /// [`PLACED`] on disk, adopted by a scan: a Title with no Want.
    async fn adopted(&mut self) {
        let path = self.path("films").join(PLACED);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        write(&path, "found on disk", 2);
        let scanned = self.engine.scan_library().await.unwrap().unwrap();
        let adopted = &scanned.media_paths[&MediaPathId::new("films")].adopted_list;
        self.title_id = Some(adopted[0].title_id.clone());
    }
}

/// A Title a scan adopted has no Want. Removed, it adopts its kept file all the same when it is
/// asked for by name, and when a Want of another name is matched to it.
#[tokio::test(start_paused = true)]
async fn an_adopted_title_removed_takes_its_kept_file_back_by_an_add_and_by_a_match() {
    for case in ["asked", "matched"] {
        let mut h = Harness::new();
        h.adopted().await;
        h.remove_keeping_the_file().await;
        if case == "asked" {
            h.ask_again().await;
        } else {
            h.metadata(moss_lane());
            // Misspelled, so it names a Title of its own until the match.
            let asked =
                json!({"kind": "show", "name": "Mos Lane", "year": 2019, "profile_id": "top"});
            let want = h.call("title_create", asked).await;
            let matched = json!({"title_id": want["title"]["id"], "match_ids": {"tmdb_id": 7}});
            let matched = h.call("title_update", matched).await;
            assert_eq!(matched["title"]["id"], json!(h.title_id), "{case}");
        }
        assert_eq!(h.state().await, PartState::Available, "{case}");
        assert_eq!(h.live().await, [format!("films:{PLACED}")], "{case}");
        assert_eq!(h.unmatched().await, [], "{case}");
    }
}

/// A Title has one Want: another matched to it is refused while that one is open, and takes the
/// place of a canceled one, whether the Title was removed or not. The canceled one's id still
/// finds the Title.
#[tokio::test(start_paused = true)]
async fn a_match_takes_the_place_of_a_canceled_want_and_not_of_an_open_one() {
    for case in ["open", "canceled", "removed"] {
        let mut h = Harness::new();
        h.metadata(moss_lane());
        let named = |name| json!({"kind": "show", "name": name, "year": 2019, "profile_id": "top"});
        let first = h.call("title_create", named("Moss Lane")).await;
        let matched = json!({"title_id": first["title"]["id"], "match_ids": {"tmdb_id": 7}});
        let title_id = h.call("title_update", matched).await["title"]["id"].clone();
        match case {
            "canceled" => {
                h.call("title_cancel", json!({"title_id": first["title"]["id"]}))
                    .await;
            }
            "removed" => {
                h.call(
                    "title_delete",
                    json!({"title_id": title_id, "deletes_files": false}),
                )
                .await;
            }
            _ => {}
        }

        let second = h.call("title_create", named("Mos Lane")).await;
        let input = json!({"title_id": second["title"]["id"], "match_ids": {"tmdb_id": 7}});
        let matched = common::try_call(&h.registry, "title_update", input).await;
        let old = h.call("title_read", json!({"want_id": first["id"]})).await;
        if case == "open" {
            let refused = matched.unwrap_err();
            assert!(refused.message.contains("already wanted"), "{refused:?}");
            assert_ne!(old["want"]["state"], "canceled", "{case}");
            continue;
        }
        assert_eq!(matched.unwrap()["title"]["id"], title_id, "{case}");
        let got = h.call("title_read", json!({"title_id": title_id})).await;
        let want = &got["want"];
        assert_eq!(want["id"], second["id"], "{case}");
        assert_ne!(want["state"], "canceled", "{case}");
        assert_eq!(old["title"]["id"], title_id, "{case}");
        assert_ne!(got["title"]["removed"], true, "{case}");
    }
}

impl Harness {
    /// The metadata operations, with a source that knows only `title`.
    fn metadata(&mut self, title: TitleMetadata) {
        self.source.set(title);
        let source: Arc<dyn MetadataSource> = self.source.clone();
        let served = want::Served {
            unplaceable_of: media_path_storage::unplaceable_of(
                self.library_config.clone(),
                self.world.mode,
            ),
            has_indexer: Arc::new(|_| true),
            is_searched: Arc::new(|_| true),
            judged_of: bowerbird_engine::judged_of(self.profiles.clone()),
        };
        bowerbird_metadata::register(
            &mut self.registry,
            &source,
            &self.rig.store,
            &self.rig.bus,
            &self.rig.library_config,
            &bowerbird_http::cache::Caches::new(self.rig.path("cache")),
            &served,
            self.rig.world.mode,
            &bowerbird_wants::testing::no_refresh_queue(),
        )
        .unwrap();
    }
}

/// A film removed with its file kept (deleting off) lists that file under Removed at
/// the next scan, naming the removed Title, whose page offers the Add that takes it back
/// (BEHAVIORS.md 1.7); a file no Title held names none. Its Add says one file comes back,
/// and once asked again the file leaves the list. Removed once more, it can be ignored, the one
/// action Removed offers: no Title in the Library holds it, so it is not refused as a media file.
#[tokio::test(start_paused = true)]
async fn a_removed_films_kept_file_is_listed_taken_back_and_ignored() {
    let mut h = Harness::new();
    let title_id = h.removed_film().await;
    let removed = json!({"reasons": ["removed"]});
    let kept = json!([{"media_path_id": "films", "path": FILM, "reason": "removed",
                       "title_id": title_id}]);
    let listed = h.call("library_unmatched", removed.clone()).await;
    assert_eq!(listed["items"], kept, "removed");
    let title = h.call("title_read", json!({"title_id": title_id})).await;
    assert_eq!(title["title"]["removed"], true, "removed");

    let stray = h.path("films").join("stray.mkv");
    write(&stray, "found on disk", 2);
    h.engine.scan_library().await.unwrap().unwrap();
    let both = json!({"reasons": ["removed", "no_year"]});
    let listed = h.call("library_unmatched", both).await;
    let named: Vec<(&Value, &Value)> = (listed["items"].as_array().unwrap().iter())
        .map(|item| (&item["path"], &item["title_id"]))
        .collect();
    assert_eq!(
        named,
        [
            (&json!(FILM), &json!(title_id)),
            (&json!("stray.mkv"), &Value::Null)
        ],
        "a stray file"
    );

    let film = json!({"kind": "film", "tmdb_id": 8});
    let looked = h.call("metadata_lookup", film).await;
    assert_eq!(looked["known"]["kept"], 1, "looked up");
    let asked = json!({"kind": "film", "name": "Quillmere", "year": 2019,
                       "ids": {"tmdb_id": 8}, "profile_id": "top"});
    h.call("title_create", asked).await;
    let listed = h.call("library_unmatched", removed.clone()).await;
    assert_eq!(listed["items"], json!([]), "asked again");
    assert_eq!(h.live().await, [format!("films:{FILM}")], "asked again");

    h.call(
        "title_delete",
        json!({"title_id": title_id, "deletes_files": false}),
    )
    .await;
    h.engine.scan_library().await.unwrap().unwrap();
    let listed = h.call("library_unmatched", removed).await;
    assert_eq!(listed["items"], kept, "removed again");
    let ignore = json!({"media_path_id": "films", "path": FILM});
    let ignored = h.call("library_ignore", ignore).await;
    assert_eq!(ignored["ignored"], true, "ignored");
    let listed = h.call("library_unmatched", json!({})).await;
    assert_eq!(listed["ignored"], json!({"films": [FILM]}), "ignored");
}

impl Harness {
    /// [`FILM`] adopted by a scan and matched, then removed with deleting off and scanned
    /// again, with the library operations registered.
    async fn removed_film(&mut self) -> TitleId {
        self.metadata(film_entry());
        bowerbird_library::register(
            &mut self.registry,
            &self.rig.store,
            &self.rig.bus,
            &self.rig.library_config,
            &self.rig.profiles,
            self.rig.engine.library_scan(),
            &Default::default(),
            &bowerbird_wants::testing::no_remove_refused(),
            &self.rig.engine.facts_of(),
        )
        .unwrap();
        let path = self.path("films").join(FILM);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        write(&path, "found on disk", 2);
        let scanned = self.engine.scan_library().await.unwrap().unwrap();
        let title_id = scanned.media_paths[&MediaPathId::new("films")].adopted_list[0]
            .title_id
            .clone();
        self.call(
            "title_update",
            json!({"title_id": title_id, "match_ids": {"tmdb_id": 8}}),
        )
        .await;
        self.call(
            "title_delete",
            json!({"title_id": title_id, "deletes_files": false}),
        )
        .await;
        self.engine.scan_library().await.unwrap().unwrap();
        title_id
    }
}

/// A film on disk in its own folder.
const FILM: &str = "Quillmere (2019)/Quillmere (2019) [Bluray-1080p].mkv";

/// The film at [`FILM`] as a metadata source has it.
fn film_entry() -> TitleMetadata {
    TitleMetadata {
        kind: Kind::Film,
        name: "Quillmere".into(),
        year: Some(2019),
        ids: ExternalIds {
            tmdb_id: Some(8),
            ..ExternalIds::default()
        },
        parts: vec![PartMetadata {
            release_dates: ReleaseDates {
                digital: Some("2019-01-01".into()),
                ..ReleaseDates::default()
            },
            running_minutes: Some(100),
            ..PartMetadata::default()
        }],
        ..moss_lane()
    }
}

/// Moss Lane as a metadata source has it.
fn moss_lane() -> TitleMetadata {
    TitleMetadata {
        ids: ExternalIds {
            tmdb_id: Some(7),
            ..ExternalIds::default()
        },
        parts: vec![PartMetadata {
            season: Some(1),
            number: Some(1),
            release_dates: ReleaseDates {
                air: Some("2019-01-01".into()),
                ..ReleaseDates::default()
            },
            running_minutes: Some(60),
            ..PartMetadata::default()
        }],
        ..TitleMetadata::new(Kind::Show, "Moss Lane", Some(2019))
    }
}
