//! #1233: a Title removed with its file left on disk, then asked for again, adopts that file
//! at once; a stranger's file at the same name is still refused. A Title a Want is
//! matched to adopts it too (#1257). The real Placer and real scans over a temp folder.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(
    clippy::disallowed_methods,
    reason = "tests lay out their own Download and Library files"
)]

mod common;

use std::io::{Read, Write};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use bowerbird_core::fake::{FakeFeed, FakeMetadataSource};
use bowerbird_core::id::{MediaPathId, TitleId, UserId};
use bowerbird_core::plugin::{
    ClientDownloadId, DownloadFile, MetadataSource, PartMetadata, ReleaseDates, TitleMetadata,
};
use bowerbird_core::{
    CallContext, Caller, ExternalIds, Kind, LibraryPath, PartState, Registry, Release,
};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_files::placer::FilePlacer;
use bowerbird_library::{media_file, media_path_storage};
use bowerbird_profiles::Profiles;
use bowerbird_wants::want;
use common::{World, now};
use serde_json::{Value, json};

const MINUTE: i64 = 60;
const GB: u64 = 1_000_000_000;
const PLACED: &str = "Moss Lane (2019)/Season 01/Moss Lane - S01E01 [WEBDL-1080p].mkv";
/// Below the Level's target.
const FIRST: &str = "Moss.Lane.S01E01.1080p.WEB-DL-GROUP";
/// [`FIRST`] from another group.
const AGAIN: &str = "Moss.Lane.S01E01.1080p.WEB-DL-THIRD";
/// On target at the same Level: it betters [`FIRST`] and takes its file's name.
const ON_TARGET: &str = "Moss.Lane.S01E01.1080p.WEB-DL-ELITE";

/// One 1080p Level, 1 to 10 GB an hour, 5 on target.
fn profiles() -> Profiles {
    common::profiles(json!({"top": {
        "levels": [{ "resolution": "1080p", "min": "1GB/h", "max": "10GB/h",
                     "target": "5GB/h" }],
    }}))
}

/// A sparse video of `gb` GB starting `mark`: a Level measures a placed file's size.
fn write(path: &Path, mark: &str, gb: u64) {
    let file = std::fs::File::create(path).unwrap();
    (&file).write_all(mark.as_bytes()).unwrap();
    file.set_len(gb * GB).unwrap();
}

fn release(name: &str, gb: u64) -> Release {
    Release {
        bytes: Some(gb * GB),
        ..common::release_from("tracker", name)
    }
}

/// One test at a time: each copies videos of several GB, in full where the disk shares no
/// blocks, and together they fill CI's. Why this file is its own program too.
static DISK: Mutex<()> = Mutex::new(());

struct Harness {
    world: World,
    indexer: Arc<FakeFeed>,
    engine: Engine,
    registry: Registry,
    now: i64,
    title_id: Option<TitleId>,
    /// Last: the World deletes its files first.
    _disk: MutexGuard<'static, ()>,
}

impl Harness {
    fn new() -> Self {
        let disk = DISK.lock().unwrap_or_else(PoisonError::into_inner);
        let mut world = World::new();
        let indexer = FakeFeed::new(true);
        let plugins = Plugins {
            indexers: common::indexers(vec![("tracker", indexer.clone())]),
            profiles: profiles(),
            placer: Arc::new(FilePlacer),
            ..world.plugins()
        };
        world.storage.delete_files_of_removed_titles = false;
        let engine = world.engine(world.settings(), plugins);
        let registry = world.registry_with(&profiles(), &engine);
        Self {
            world,
            indexer,
            engine,
            registry,
            now: now(),
            title_id: None,
            _disk: disk,
        }
    }

    async fn call(&self, name: &str, input: Value) -> Value {
        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        self.registry.call(context, name, input).await.unwrap()
    }

    async fn tick(&self) {
        for _ in 0..3 {
            self.engine.tick_at(self.now).await.unwrap();
        }
    }

    /// `name` of `gb` GB appears in the Feed; if it is taken, its Download completes with
    /// one video that size, starting `mark`.
    async fn feed(&mut self, name: &str, gb: u64, mark: &str) {
        let before = self.world.client.added().len();
        self.indexer.publish([release(name, gb)]);
        self.now += 16 * MINUTE;
        self.engine.follow(self.now).await;
        self.tick().await;
        let added = self.world.client.added().len();
        if added == before {
            return;
        }
        let file = self.world.path(format!("downloads/{name}/{name}.mkv"));
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        write(&file, mark, gb);
        let files = vec![DownloadFile {
            path: file,
            bytes: gb * GB,
        }];
        let id = ClientDownloadId::new(format!("fake-{added}"));
        self.world.client.complete(&id, files);
        self.tick().await;
    }

    fn taken(&self) -> Vec<String> {
        let added = self.world.client.added().into_iter();
        added.map(|release| release.name).collect()
    }

    /// The mark the file at `relative` in `films` starts with.
    fn on_disk(&self, relative: &str) -> String {
        let mut start = [0; 64];
        let path = self.world.path("films").join(relative);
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
        let parts = self.world.store.call(move |c| want::parts(c, &title_id));
        parts.await.unwrap()[0].state
    }

    /// `library_unmatched`'s paths and reasons.
    async fn unmatched(&self) -> Vec<(String, String)> {
        self.world
            .store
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
        let want = (self.world)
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
        self.call("title_remove", json!({"title_id": title_id}))
            .await;
        let id = title_id.clone();
        self.world
            .store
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
        self.call("want_add", asked).await;
    }
}

/// Asked for again, the kept file is the Title's at once, with no scan: its Part is held,
/// nothing lists it unmatched, and another copy in the Feed is not fetched.
#[tokio::test(start_paused = true)]
async fn a_removed_title_asked_again_adopts_its_kept_file_at_once() {
    let mut h = Harness::new();
    h.removed_with_its_file_kept().await;

    h.ask_again().await;
    assert_eq!(h.state().await, PartState::Available);
    assert_eq!(h.world.live().await, [format!("films:{PLACED}")]);
    assert_eq!(h.unmatched().await, []);

    h.feed(AGAIN, 2, "another copy").await;
    assert_eq!(h.taken(), [FIRST], "held: nothing fetched");
}

/// An on-target Release then replaces the kept file under its name; the Part never needs
/// help.
#[tokio::test(start_paused = true)]
async fn an_on_target_release_replaces_the_kept_file() {
    let mut h = Harness::new();
    h.removed_with_its_file_kept().await;
    h.ask_again().await;

    h.feed(ON_TARGET, 5, "on target").await;
    assert_eq!(h.taken(), [FIRST, ON_TARGET]);
    assert_eq!(h.on_disk(PLACED), "on target");
    assert_eq!(h.state().await, PartState::Available);
    assert_eq!(h.world.live().await, [format!("films:{PLACED}")]);
}

/// Another file put at the kept file's path since is a stranger's: it is not adopted, and
/// the Guard refuses to place over it.
#[tokio::test(start_paused = true)]
async fn a_strangers_file_at_the_kept_files_path_is_neither_adopted_nor_replaced() {
    let mut h = Harness::new();
    h.removed_with_its_file_kept().await;
    write(
        &h.world.path("films").join(PLACED),
        "a person's own video",
        3,
    );

    h.ask_again().await;
    assert_eq!(h.state().await, PartState::Missing);
    assert_eq!(h.world.live().await, Vec::<String>::new());

    h.feed(AGAIN, 2, "the first copy again").await;
    assert_eq!(h.taken(), [FIRST, AGAIN]);
    assert_eq!(h.on_disk(PLACED), "a person's own video");
    assert_eq!(h.state().await, PartState::Missing);
    let refused = h.world.store.call(|c| {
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
        refused.ends_with("is not this Title's file; move it, then retry"),
        "{refused}"
    );
}

impl Harness {
    /// [`PLACED`] on disk, adopted by a scan: a Title with no Want.
    async fn adopted(&mut self) {
        let path = self.world.path("films").join(PLACED);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        write(&path, "found on disk", 2);
        let scanned = self.engine.scan_library().await.unwrap().unwrap();
        let adopted = &scanned.media_paths[&MediaPathId::new("films")].adopted_list;
        self.title_id = Some(adopted[0].title_id.clone());
    }
}

/// A Title a scan adopted has no Want; asked for after its removal, it adopts its kept file
/// all the same.
#[tokio::test(start_paused = true)]
async fn an_adopted_title_asked_for_after_its_removal_adopts_its_kept_file() {
    let mut h = Harness::new();
    h.adopted().await;
    h.remove_keeping_the_file().await;

    h.ask_again().await;
    assert_eq!(h.state().await, PartState::Available);
    assert_eq!(h.world.live().await, [format!("films:{PLACED}")]);
    assert_eq!(h.unmatched().await, []);
}

/// A Want matched to a removed Title takes it back with its kept file.
#[tokio::test(start_paused = true)]
async fn a_want_matched_to_a_removed_title_adopts_its_kept_file() {
    let mut h = Harness::new();
    h.adopted().await;
    h.remove_keeping_the_file().await;
    h.metadata(moss_lane());

    // Misspelled, so it names a Title of its own until the match.
    let asked = json!({"kind": "show", "name": "Mos Lane", "year": 2019, "profile_id": "top"});
    let want = h.call("want_add", asked).await;
    let matched = json!({"want_id": want["id"], "tmdb_id": 7});
    let matched = h.call("want_match", matched).await;
    assert_eq!(matched["want"]["title"]["id"], json!(h.title_id));
    assert_eq!(h.state().await, PartState::Available);
    assert_eq!(h.world.live().await, [format!("films:{PLACED}")]);
    assert_eq!(h.unmatched().await, []);
}

impl Harness {
    /// The metadata operations, with a source that knows only `title`.
    fn metadata(&mut self, title: TitleMetadata) {
        let source: Arc<dyn MetadataSource> = Arc::new(FakeMetadataSource {
            titles: vec![title],
        });
        let served = want::Served {
            unplaceable_of: media_path_storage::unplaceable_of(
                self.world.library_config.clone(),
                self.world.mode,
            ),
            has_indexer: Arc::new(|_| true),
            judged_of: bowerbird_engine::judged_of(
                profiles(),
                bowerbird_settings::Live::fixed(bowerbird_engine::EngineSettings::default()),
            ),
        };
        bowerbird_metadata::register(
            &mut self.registry,
            &source,
            &self.world.store,
            &self.world.bus,
            &self.world.library_config,
            &bowerbird_http::cache::Caches::new(self.world.path("cache")),
            &served,
            self.world.mode,
            &bowerbird_wants::testing::no_refresh_queue(),
        )
        .unwrap();
    }
}

/// #2221: a film removed with its file kept (deleting off) lists that file under Removed at
/// the next scan, and its Add says one file comes back. Asked again, the file leaves the list.
#[tokio::test(start_paused = true)]
async fn a_removed_films_kept_file_is_listed_under_removed() {
    let mut h = Harness::new();
    let title_id = h.removed_film().await;

    let removed = json!({"reasons": ["removed"]});
    let listed = h.call("library_unmatched", removed.clone()).await;
    let paths: Vec<&Value> = listed["items"].as_array().unwrap().iter().collect();
    assert_eq!(
        paths,
        [
            &json!({"media_path_id": "films", "path": FILM, "reason": "removed",
                 "title_id": title_id})
        ]
    );
    let looked = h
        .call("title_lookup", json!({"kind": "film", "tmdb_id": 8}))
        .await;
    assert_eq!(looked["known"]["kept"], 1);

    let asked = json!({"kind": "film", "name": "Quillmere", "year": 2019,
                       "ids": {"tmdb_id": 8}, "profile_id": "top"});
    h.call("want_add", asked).await;
    let listed = h.call("library_unmatched", removed).await;
    assert_eq!(listed["items"], json!([]));
    assert_eq!(h.world.live().await, [format!("films:{FILM}")]);
}

/// #2444: a kept file names the removed Title it was kept from, whose page offers the Add
/// that takes it back (BEHAVIORS.md 1.7); a file no Title held names none.
#[tokio::test(start_paused = true)]
async fn a_removed_films_kept_file_names_the_title_it_was_kept_from() {
    let mut h = Harness::new();
    let title_id = h.removed_film().await;
    let stray = h.world.path("films").join("stray.mkv");
    write(&stray, "found on disk", 2);
    h.engine.scan_library().await.unwrap().unwrap();

    let listed = h
        .call(
            "library_unmatched",
            json!({"reasons": ["removed", "no_year"]}),
        )
        .await;
    let named: Vec<(&Value, &Value)> = listed["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| (&item["path"], &item["title_id"]))
        .collect();
    assert_eq!(
        named,
        [
            (&json!(FILM), &json!(title_id)),
            (&json!("stray.mkv"), &Value::Null)
        ]
    );
    let title = h.call("title_get", json!({"title_id": title_id})).await;
    assert_eq!(title["title"]["removed"], true);
}

/// Ignore is the one action Removed offers: no Title in the Library holds the kept file, so it
/// is not refused as a media file.
#[tokio::test(start_paused = true)]
async fn a_removed_films_kept_file_can_be_ignored() {
    let mut h = Harness::new();
    h.removed_film().await;

    let ignore = json!({"media_path_id": "films", "path": FILM});
    let ignored = h.call("library_ignore", ignore).await;
    assert_eq!(ignored["ignored"], true);
    let listed = h.call("library_unmatched", json!({})).await;
    assert_eq!(listed["ignored"], json!({"films": [FILM]}));
}

impl Harness {
    /// [`FILM`] adopted by a scan and matched, then removed with deleting off and scanned
    /// again, with the library operations registered.
    async fn removed_film(&mut self) -> TitleId {
        self.metadata(film_entry());
        bowerbird_library::register(
            &mut self.registry,
            &self.world.store,
            &self.world.bus,
            &self.world.library_config,
            self.engine.library_scan(),
            &Default::default(),
            &bowerbird_wants::testing::no_remove_refused(),
            &self.engine.facts_of(),
        )
        .unwrap();
        let path = self.world.path("films").join(FILM);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        write(&path, "found on disk", 2);
        let scanned = self.engine.scan_library().await.unwrap().unwrap();
        let title_id = scanned.media_paths[&MediaPathId::new("films")].adopted_list[0]
            .title_id
            .clone();
        self.call("title_refresh", json!({"title_id": title_id, "tmdb_id": 8}))
            .await;
        self.call("title_remove", json!({"title_id": title_id}))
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

/// A removed Title's kept file is counted by no scan, yet listed `removed`; a file nothing
/// recognizes still counts (#2735).
#[tokio::test(start_paused = true)]
async fn a_scan_does_not_count_a_removed_titles_kept_file() {
    let mut h = Harness::new();
    h.removed_with_its_file_kept().await;

    let scanned = h.engine.scan_library().await.unwrap().unwrap();
    let films = &scanned.media_paths[&MediaPathId::new("films")];
    assert_eq!((films.known, films.unmatched), (0, 0));
    assert_eq!(
        h.unmatched().await,
        [(PLACED.to_owned(), "removed".to_owned())]
    );

    let stray = h.world.path("films").join("Stray Clip.mkv");
    write(&stray, "nothing recognizes this", 2);
    let scanned = h.engine.scan_library().await.unwrap().unwrap();
    assert_eq!(scanned.media_paths[&MediaPathId::new("films")].unmatched, 1);
}
