//! #1000: what a scan finds on disk is fetched only through a Want. A file a person deleted
//! fetches nothing until its `file_gone` is answered, whatever the Title's Want, which reads
//! Needs help meanwhile (BEHAVIORS.md 8.4, #1223);
//! a Title with no Want, or one set Locked, is never searched and takes nothing
//! from a Feed (BEHAVIORS.md 8.8). Real scans and the real Placer over a temp folder.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(
    clippy::disallowed_methods,
    reason = "tests lay out and delete their own Library files"
)]

mod common;

use std::collections::BTreeMap;
use std::sync::Arc;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{LibraryId, MediaPathId, PartId, ProfileId, TitleId, UserId, WantId};
use bowerbird_core::{
    CallContext, Caller, ExternalIds, Kind, Library, PartState, Release, WantState, WarningKind,
};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_files::placer::FilePlacer;
use bowerbird_library::{LibraryConfig, LibraryScanOutput};
use bowerbird_rules::Profiles;
use bowerbird_wants::want;
use common::{World, now};
use serde_json::{Value, json};
use tokio::sync::watch;

const MINUTE: i64 = 60;
const DAY: i64 = 24 * 3600;
const GB: u64 = 1_000_000_000;

const FILM: &str = "Arrow Lake (2019)/Arrow Lake (2019) 1080p WEB-DL.mkv";
const HIGHER: &str = "Arrow.Lake.2019.2160p.WEB-DL-GROUP";

/// 2160p over 1080p, no size range: [`HIGHER`] moves a 1080p file up a Level.
fn profiles() -> Profiles {
    common::profiles(json!({"two": {
        "levels": [{ "resolution": "2160p" }, { "resolution": "1080p" }],
        "choose_after": "0s",
    }}))
}

fn release(name: &str, gb: u64) -> Release {
    Release {
        bytes: Some(gb * GB),
        ..common::release_from("tracker", name)
    }
}

struct Harness {
    world: World,
    library: watch::Sender<Arc<BTreeMap<LibraryId, Library>>>,
    indexer: Arc<FakeFeed>,
    engine: Engine,
}

impl Harness {
    /// Media path `films`, taking films and shows; a scan may find every file gone.
    fn new() -> Self {
        let mut world = World::new();
        let mut libraries = (*common::library(&[("films", world.path("films"))])).clone();
        for library in libraries.values_mut() {
            library.ask_before_dropping_more_than = bowerbird_core::Percent::whole(100);
        }
        let (library, receiver) = watch::channel(Arc::new(libraries));
        world.library_config = LibraryConfig::new(receiver);
        let indexer = FakeFeed::new(true);
        let plugins = Plugins {
            indexers: common::indexers(vec![("tracker", indexer.clone())]),
            profiles: profiles(),
            placer: Arc::new(FilePlacer),
            ..world.plugins()
        };
        let engine = world.engine(world.settings(), plugins);
        Self {
            world,
            library,
            indexer,
            engine,
        }
    }

    /// The Library's `profile_for_files_found_on_disk` from now on.
    fn profile_for_files_found_on_disk(&self, profile: &str) {
        self.library.send_modify(|libraries| {
            let mut changed = (**libraries).clone();
            for library in changed.values_mut() {
                library.profile_for_files_found_on_disk = Some(ProfileId::new(profile));
            }
            *libraries = Arc::new(changed);
        });
    }

    fn ask_before_dropping_more_than(&self, percent: u8) {
        self.library.send_modify(|libraries| {
            let mut changed = (**libraries).clone();
            for library in changed.values_mut() {
                library.ask_before_dropping_more_than = bowerbird_core::Percent::whole(percent);
            }
            *libraries = Arc::new(changed);
        });
    }

    async fn call(&self, operation: &str, input: Value) -> Value {
        let registry = self.world.registry_with(&profiles(), &self.engine);
        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        registry.call(context, operation, input).await.unwrap()
    }

    /// Each Title's `not_found` in `title_list`, by name.
    async fn not_found(&self) -> BTreeMap<String, u64> {
        let listed = self.call("title_list", json!({ "held": null })).await;
        let titles = listed["items"].as_array().unwrap();
        titles
            .iter()
            .map(|t| {
                let name = t["title"]["name"].as_str().unwrap().to_owned();
                (name, t["not_found"].as_u64().unwrap())
            })
            .collect()
    }

    /// The paths of the Title's files `title_get` serves `not_found`, and its own count.
    async fn not_found_files(&self, title_id: &TitleId) -> (Vec<String>, u64) {
        let input = json!({ "title_id": title_id, "held_or_wanted": true });
        let got = self.call("title_get", input).await;
        let files = got["media_files"].as_array().unwrap().iter();
        let paths = files
            .filter(|file| file["not_found"] == true)
            .map(|file| file["path"].as_str().unwrap().to_owned())
            .collect();
        (paths, got["not_found"].as_u64().unwrap())
    }

    fn write(&self, relative: &str) {
        let path = self.world.path("films").join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"").unwrap();
    }

    fn delete(&self, relative: &str) {
        std::fs::remove_file(self.world.path("films").join(relative)).unwrap();
    }

    async fn scan(&self) -> LibraryScanOutput {
        let scanned = self.engine.scan_library().await.unwrap().unwrap();
        let films = &scanned.media_paths[&MediaPathId::new("films")];
        assert_eq!(films.refused, None, "{scanned:#?}");
        scanned
    }

    /// [`FILM`] on disk, adopted by a scan and matched, as the worker's match leaves it.
    async fn adopted_film(&self) -> TitleId {
        self.write(FILM);
        let scanned = self.scan().await;
        let films = &scanned.media_paths[&MediaPathId::new("films")];
        assert_eq!(films.adopted, 1, "{scanned:#?}");
        self.world
            .store
            .call(|c| {
                let ids = ExternalIds::default();
                let found = want::title_for(c, Kind::Film, "Arrow Lake", Some(2019), &ids)?;
                let (title_id, _) = found.unwrap();
                c.execute(
                    "UPDATE title SET body = json_set(body, '$.metadata_at', '2026-01-01T00:00:00Z',
                         '$.ids.tmdb_id', json(?2))
                     WHERE id = ?1",
                    (&title_id, common::matched_id().to_string()),
                )?;
                Ok(title_id)
            })
            .await
            .unwrap()
    }

    /// `relative` on disk and recorded as `part`'s file at `resolution`, the Want done if it
    /// now is, as a placement leaves it.
    async fn hold(&self, part: PartId, relative: &str, resolution: &str) {
        self.write(relative);
        let relative = relative.to_owned();
        let quality =
            format!(r#"{{"source":"web_dl","resolution":"{resolution}","modifier":null}}"#);
        self.world
            .store
            .call(move |c| {
                want::set_part_state(c, &part, PartState::Available)?;
                common::hold(c, &part, "films", &relative, 0, &quality)?;
                let title_id = want::part(c, &part)?.title_id;
                want::fulfill(c, &title_id)?;
                Ok(())
            })
            .await
            .unwrap();
    }

    async fn state(&self, title_id: &TitleId) -> Option<WantState> {
        let title_id = title_id.clone();
        let want = self.world.store.call(move |c| want::of_title(c, &title_id));
        want.await.unwrap().map(|want| want.state)
    }

    async fn part_state(&self, title_id: &TitleId) -> Vec<PartState> {
        let title_id = title_id.clone();
        let parts = self.world.store.call(move |c| want::parts(c, &title_id));
        parts.await.unwrap().into_iter().map(|p| p.state).collect()
    }

    async fn run(&self, now: i64) {
        self.engine.pace_at(now).await;
        self.engine.tick_at(now).await.unwrap();
    }

    /// The backlog search and `missing_search` over a day from `start`, at the backlog search's
    /// spacing.
    async fn backlog_search_a_day(&self, start: i64) {
        for at in (0..DAY).step_by(15 * 60) {
            self.run(start + at).await;
        }
        self.engine.search_missing(start, true).await.unwrap();
        self.run(start + DAY).await;
    }

    /// `releases` appear in the Feed and the worker takes what it takes.
    async fn feed(&self, now: i64, releases: Vec<Release>) {
        self.indexer.publish(releases);
        self.engine.follow(now).await;
        self.engine.tick_at(now).await.unwrap();
        self.engine.tick_at(now).await.unwrap();
    }

    fn taken(&self) -> Vec<String> {
        let added = self.world.client.added().into_iter();
        added.map(|release| release.name).collect()
    }

    /// A TMDB id on the Title: with none, a `file_gone` offers no `want` (#2629).
    async fn matched(&self, title_id: &TitleId) {
        let title_id = title_id.clone();
        self.world
            .store
            .call(move |c| {
                c.execute(
                    "UPDATE title SET body = json_set(body, '$.ids.tmdb_id', 603) WHERE id = ?1",
                    [&title_id],
                )?;
                Ok(())
            })
            .await
            .unwrap();
    }

    async fn answer(&self, answer: &str) -> Value {
        let gone = self.world.open_warnings(WarningKind::FileGone).await;
        assert_eq!(gone.len(), 1, "{gone:#?}");
        let input = json!({ "warning_id": gone[0].id, "answer": answer });
        self.call("warning_answer", input).await
    }

    /// The Want's state as `want_list`, `want_get`, `title_get` and the open `file_gone`'s
    /// `title_want` serve it.
    async fn served_states(&self, want_id: &WantId, title_id: &TitleId) -> [Value; 4] {
        let states = json!({ "states": ["needs_help", "available"] });
        let listed = self.call("want_list", states).await;
        let listed = listed["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|want| want["id"] == want_id.as_str())
            .map(|want| want["state"].clone());
        let got = self.call("want_get", json!({ "want_id": want_id })).await;
        let title = self
            .call("title_get", json!({ "title_id": title_id }))
            .await;
        let warnings = self.call("warning_list", json!({})).await;
        let gone = warnings["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|warning| warning["kind"] == "file_gone")
            .map(|warning| warning["title_want"]["state"].clone());
        [
            listed.unwrap_or_default(),
            got["want"]["state"].clone(),
            title["want"]["state"].clone(),
            gone.unwrap_or_default(),
        ]
    }

    /// `library_scan`, then every Task it leads to, with the worker's rounds once a second:
    /// the newest run's Tasks as `kind state`, in the order queued.
    async fn scan_tasks(&self) -> Vec<String> {
        self.call("library_scan", json!({})).await;
        let engine = self.engine.clone();
        let worker = tokio::spawn(async move {
            let mut every = tokio::time::interval(std::time::Duration::from_secs(1));
            loop {
                every.tick().await;
                engine.tick().await.unwrap();
            }
        });
        self.engine.run_tasks().await;
        worker.abort();
        let listed = self.call("task_list", json!({})).await;
        (common::queue_order(&listed).iter())
            .map(|task| format!("{} {}", task["change"]["kind"], task["state"]).replace('"', ""))
            .collect()
    }

    async fn events(&self, name: &'static str) -> i64 {
        let count = self.world.store.call(move |c| {
            Ok(c.query_row(
                "SELECT count(*) FROM event WHERE name = ?1",
                [name],
                |row| row.get(0),
            )?)
        });
        count.await.unwrap()
    }
}

/// A film found on disk with no `profile_for_files_found_on_disk` has no Want: a day of the backlog search and a
/// higher Level in the Feed fetch nothing, with no Profile, with one, and once its file is
/// deleted.
#[tokio::test(start_paused = true)]
async fn a_film_with_no_want_is_never_searched_before_or_after_its_file_goes() {
    let h = Harness::new();
    let start = now();
    h.engine.follow(start).await;
    let title_id = h.adopted_film().await;
    assert_eq!(h.state(&title_id).await, None);

    h.backlog_search_a_day(start).await;
    h.feed(start + DAY, vec![release(HIGHER, 20)]).await;
    assert_eq!((h.indexer.searches(), h.taken()), (0, vec![]));

    // title_set refuses a Profile with no Want; set one under it so `available` alone
    // keeps the film from a search.
    let id = title_id.clone();
    h.world
        .store
        .call(move |c| {
            let change = want::TitleChange {
                profile_id: Some(ProfileId::new("two")),
                ..want::TitleChange::default()
            };
            want::set_title_in(c, &id, &change)
        })
        .await
        .unwrap();
    h.backlog_search_a_day(start + DAY).await;
    h.feed(start + 2 * DAY, vec![release(HIGHER, 20)]).await;
    assert_eq!((h.indexer.searches(), h.taken()), (0, vec![]));

    h.delete(FILM);
    assert_eq!(
        h.scan().await.media_paths[&MediaPathId::new("films")].gone,
        1
    );
    assert_eq!(h.world.open_warnings(WarningKind::FileGone).await.len(), 1);
    h.backlog_search_a_day(start + 2 * DAY).await;
    h.feed(start + 3 * DAY, vec![release(HIGHER, 20)]).await;
    assert_eq!((h.indexer.searches(), h.taken()), (0, vec![]));
    assert_eq!(h.state(&title_id).await, None, "a scan asks for nothing");
}

/// The `profile_for_files_found_on_disk` scan gives a matched film its one Want, done at once: never
/// searched, and a higher Level from a Feed is taken (BEHAVIORS.md 8.8).
#[tokio::test(start_paused = true)]
async fn profile_for_files_found_on_disk_gives_a_done_want_from_a_scan_that_a_feed_upgrades() {
    let h = Harness::new();
    let start = now();
    h.engine.follow(start).await;
    let title_id = h.adopted_film().await;
    h.profile_for_files_found_on_disk("two");
    h.scan().await;
    assert_eq!(h.state(&title_id).await, Some(WantState::Available));

    h.backlog_search_a_day(start).await;
    assert_eq!(h.indexer.searches(), 0);
    h.feed(start + DAY, vec![release(HIGHER, 20)]).await;
    assert_eq!(h.taken(), [HIGHER]);
}

/// #2792: the scan Task whose `profile_for_files_found_on_disk` gives an adopted, matched film its Want
/// queues one `title.search` for it, which asks the Tracker once; a second scan of the same
/// file queues none.
///
/// Mutation: the scan Task leaving out `wanted`: no `title.search` runs and the Tracker is
/// never asked.
#[tokio::test(start_paused = true)]
async fn an_adopted_film_is_searched_once_through_the_queue_and_a_second_scan_queues_none() {
    let h = Harness::new();
    h.adopted_film().await;
    h.profile_for_files_found_on_disk("two");

    assert_eq!(
        h.scan_tasks().await,
        ["media_path.scan done", "title.search done"]
    );
    assert_eq!(h.indexer.searches(), 1);

    assert_eq!(h.scan_tasks().await, ["media_path.scan done"]);
    assert_eq!(h.indexer.searches(), 1, "no second search");
}

/// #2293: a save that clears `profile_for_files_found_on_disk`, so it may remove that Profile, while a scan
/// runs leaves no film on it. The save is held on the store's connection, as a real one runs.
#[tokio::test(start_paused = true)]
async fn a_scan_gives_no_profile_for_files_found_on_disk_a_save_cleared_during_it() {
    let h = Harness::new();
    h.engine.follow(now()).await;
    let title_id = h.adopted_film().await;
    h.profile_for_files_found_on_disk("two");
    let (held, holding) = tokio::sync::oneshot::channel();
    let (go, wait) = std::sync::mpsc::channel::<()>();
    let library = h.library.clone();
    let save = tokio::spawn(h.world.store.call(move |_| {
        held.send(()).unwrap();
        wait.recv().unwrap();
        library.send_modify(|libraries| {
            let mut changed = (**libraries).clone();
            for library in changed.values_mut() {
                library.profile_for_files_found_on_disk = None;
            }
            *libraries = Arc::new(changed);
        });
        Ok(())
    }));
    holding.await.unwrap();

    let mut scan = std::pin::pin!(h.engine.scan_library());
    // One poll reads the Library, then waits on the connection the save holds.
    let polled =
        std::future::poll_fn(|cx| std::task::Poll::Ready(scan.as_mut().poll(cx).is_pending()));
    assert!(polled.await);
    go.send(()).unwrap();
    save.await.unwrap().unwrap();
    scan.await.unwrap().unwrap();

    assert_eq!(h.state(&title_id).await, None);
}

/// A film set Locked keeps no Profile when `profile_for_files_found_on_disk` comes: no Want, no
/// search, and the Feed's higher Level is not taken.
#[tokio::test(start_paused = true)]
async fn a_film_set_never_to_upgrade_gets_no_want_from_profile_for_files_found_on_disk() {
    let h = Harness::new();
    let start = now();
    h.engine.follow(start).await;
    let title_id = h.adopted_film().await;
    let id = title_id.clone();
    h.world
        .store
        .call(move |c| {
            let change = want::TitleChange {
                locked: Some(true),
                ..want::TitleChange::default()
            };
            want::set_title_in(c, &id, &change)
        })
        .await
        .unwrap();
    h.profile_for_files_found_on_disk("two");
    h.scan().await;
    assert_eq!(h.state(&title_id).await, None);

    h.backlog_search_a_day(start).await;
    h.feed(start + DAY, vec![release(HIGHER, 20)]).await;
    assert_eq!((h.indexer.searches(), h.taken()), (0, vec![]));
}

/// A done film whose file a person deleted: its Part goes `skipped`, the Want reads Needs
/// help everywhere it is served, and nothing is fetched, not even a higher Level from a
/// Feed, until `want` answers its `file_gone`.
#[tokio::test(start_paused = true)]
async fn a_done_films_deleted_file_is_fetched_only_once_wanted_again() {
    let h = Harness::new();
    let start = now();
    h.engine.follow(start).await;
    let (want, part) = h
        .world
        .matched_film("Arrow Lake", 2019, "two", PartState::Missing, Some(120))
        .await;
    h.matched(&want.title.id).await;
    h.hold(part, FILM, "1080p").await;
    assert_eq!(h.state(&want.title.id).await, Some(WantState::Available));

    h.delete(FILM);
    assert_eq!(
        h.scan().await.media_paths[&MediaPathId::new("films")].gone,
        1
    );
    let needs_help = json!("needs_help");
    let served = h.served_states(&want.id, &want.title.id).await;
    assert_eq!(served, [(); 4].map(|()| needs_help.clone()));
    h.backlog_search_a_day(start).await;
    h.feed(start + DAY, vec![release(HIGHER, 20)]).await;
    assert_eq!((h.indexer.searches(), h.taken()), (0, vec![]));
    assert_eq!(h.part_state(&want.title.id).await, [PartState::Skipped]);
    assert_eq!(h.state(&want.title.id).await, Some(WantState::NeedsHelp));
    assert_eq!(h.events("want_fulfilled").await, 1, "only the first time");

    let answered = h.answer("want").await;
    assert_eq!(
        answered["jobs"].as_array().unwrap().len(),
        1,
        "{answered:#}"
    );
    h.run(start + DAY + MINUTE).await;
    assert_eq!(h.indexer.searches(), 1);
}

/// #2629: a Title no metadata source matched has no id to search by, so its `file_gone`
/// offers Remove only and refuses `want`.
#[tokio::test(start_paused = true)]
async fn a_gone_file_on_a_title_with_no_match_offers_no_want_it_again() {
    let h = Harness::new();
    h.engine.follow(now()).await;
    let (want, part) = h
        .world
        .matched_film("Arrow Lake", 2019, "two", PartState::Missing, Some(120))
        .await;
    h.world
        .store
        .call(move |c| {
            c.execute(
                "UPDATE title SET body = json_set(body, '$.ids.tmdb_id', NULL) WHERE id = ?1",
                [&want.title.id],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    h.hold(part, FILM, "1080p").await;
    h.delete(FILM);
    h.scan().await;
    let gone = h.world.open_warnings(WarningKind::FileGone).await;
    assert_eq!(gone.len(), 1, "{gone:#?}");
    let shown = h
        .call("warning_get", json!({ "warning_id": gone[0].id }))
        .await;
    assert_eq!(shown["answers"], json!(["remove"]), "{shown:#}");
    let input = json!({ "warning_id": gone[0].id, "answer": "want" });
    let registry = h.world.registry_with(&profiles(), &h.engine);
    let context = CallContext {
        caller: Caller::User(UserId::generate()),
    };
    assert!(
        registry
            .call(context, "warning_answer", input)
            .await
            .is_err()
    );
}

/// An open Want, a running show with both episodes held: the episode whose file a person deleted is
/// neither searched by the backlog search nor taken from a Feed until `want` answers its
/// `file_gone`, and the Want reads Needs help meanwhile.
#[tokio::test(start_paused = true)]
async fn an_open_wants_deleted_episode_is_fetched_only_once_wanted_again() {
    let h = Harness::new();
    let start = now();
    h.engine.follow(start).await;
    let want = h
        .world
        .matched_show("Copper Street", 2019, "two", &[(1, 1), (1, 2)], Some(60))
        .await;
    let title_id = want.title.id.clone();
    let parts = h.world.store.call(move |c| want::parts(c, &title_id));
    let parts = parts.await.unwrap();
    let first = "Copper Street (2019)/Season 01/Copper Street - S01E01 1080p WEB-DL.mkv";
    let second = "Copper Street (2019)/Season 01/Copper Street - S01E02 2160p WEB-DL.mkv";
    h.hold(parts[0].id.clone(), first, "1080p").await;
    // At the top Level, so the open Want searches nothing for it.
    h.hold(parts[1].id.clone(), second, "2160p").await;
    assert_eq!(h.state(&want.title.id).await, Some(WantState::MayReturn));

    h.delete(first);
    assert_eq!(
        h.scan().await.media_paths[&MediaPathId::new("films")].gone,
        1
    );
    h.backlog_search_a_day(start).await;
    let offered = release("Copper.Street.S01E01.2160p.WEB-DL-GROUP", 5);
    h.feed(start + DAY, vec![offered]).await;
    assert_eq!((h.indexer.searches(), h.taken()), (0, vec![]));
    assert_eq!(
        h.part_state(&want.title.id).await,
        [PartState::Skipped, PartState::Available]
    );
    assert_eq!(h.state(&want.title.id).await, Some(WantState::NeedsHelp));

    let answered = h.answer("want").await;
    assert_eq!(
        answered["jobs"].as_array().unwrap().len(),
        1,
        "{answered:#}"
    );
    h.run(start + DAY + MINUTE).await;
    assert_eq!(h.indexer.searches(), 2, "the episode, then its season");
}

/// BEHAVIORS.md 7.6: a dismissed `file_gone` counts again among the Warnings when another
/// file of the show goes. Two show: the second file's new Warning, and the first raised
/// again, which `warning::raise` un-dismisses.
#[tokio::test(start_paused = true)]
async fn a_dismissed_file_gone_shows_again_when_another_file_goes() {
    let h = Harness::new();
    let want = h
        .world
        .matched_show("Copper Street", 2019, "two", &[(1, 1), (1, 2)], Some(60))
        .await;
    let title_id = want.title.id.clone();
    let parts = h.world.store.call(move |c| want::parts(c, &title_id));
    let parts = parts.await.unwrap();
    let first = "Copper Street (2019)/Season 01/Copper Street - S01E01 2160p WEB-DL.mkv";
    let second = "Copper Street (2019)/Season 01/Copper Street - S01E02 2160p WEB-DL.mkv";
    h.hold(parts[0].id.clone(), first, "2160p").await;
    h.hold(parts[1].id.clone(), second, "2160p").await;
    let shown = || async {
        let input = json!({ "dismissed": false, "newest_first": true });
        let listed = h.call("warning_list", input).await;
        let items = listed["items"].as_array().unwrap().iter();
        let ids: Vec<String> = items
            .map(|w| w["id"].as_str().unwrap().to_owned())
            .collect();
        ids
    };

    h.delete(first);
    h.scan().await;
    let gone = h.world.open_warnings(WarningKind::FileGone).await;
    let id = gone[0].id.to_string();
    h.call("warning_dismiss", json!({ "warning_id": id })).await;
    assert_eq!(shown().await, Vec::<String>::new(), "dismissed");
    h.scan().await;
    assert_eq!(shown().await, Vec::<String>::new(), "nothing more gone");

    h.delete(second);
    h.scan().await;
    let shown = shown().await;
    assert_eq!(shown.len(), 2, "{shown:?}");
    assert!(shown.contains(&id), "the dismissed one shows again");
}

/// #1222: a scan refused `too_many_gone` marks each missing file not found, counted beside
/// its film or show, and nothing else moves: Parts, Wants, Warnings and searches. The next
/// scan not refused clears every mark, whether the file is back, moved or gone.
#[tokio::test(start_paused = true)]
async fn a_refused_scan_counts_missing_files_not_found_until_a_scan_settles_them() {
    let h = Harness::new();
    let start = now();
    h.engine.follow(start).await;
    let (film, part) = h
        .world
        .matched_film("Arrow Lake", 2019, "two", PartState::Missing, Some(120))
        .await;
    let film_path = "Arrow Lake (2019)/Arrow Lake (2019) 2160p WEB-DL.mkv";
    h.hold(part, film_path, "2160p").await;
    let show = h
        .world
        .matched_show(
            "Copper Street",
            2019,
            "two",
            &[(1, 1), (1, 2), (1, 3)],
            Some(60),
        )
        .await;
    let title_id = show.title.id.clone();
    let parts = h.world.store.call(move |c| want::parts(c, &title_id));
    let parts = parts.await.unwrap();
    let episode = |n: u32| {
        format!("Copper Street (2019)/Season 01/Copper Street - S01E0{n} 2160p WEB-DL.mkv")
    };
    for (part, n) in parts.iter().zip(1..) {
        h.hold(part.id.clone(), &episode(n), "2160p").await;
    }
    let states = (h.state(&film.title.id).await, h.state(&show.title.id).await);
    let none = BTreeMap::from([
        ("Arrow Lake".to_owned(), 0),
        ("Copper Street".to_owned(), 0),
    ]);
    assert_eq!(h.not_found().await, none);

    h.ask_before_dropping_more_than(10);
    let outside = h.world.path("outside");
    std::fs::create_dir_all(&outside).unwrap();
    let films = h.world.path("films");
    for (relative, aside) in [
        (film_path.to_owned(), "film"),
        (episode(1), "1"),
        (episode(2), "2"),
    ] {
        std::fs::rename(films.join(&relative), outside.join(aside)).unwrap();
    }
    let refused = h.engine.scan_library().await;
    assert!(refused.is_err(), "{refused:#?}");
    let counted = BTreeMap::from([
        ("Arrow Lake".to_owned(), 1),
        ("Copper Street".to_owned(), 2),
    ]);
    assert_eq!(h.not_found().await, counted);
    assert_eq!(
        h.not_found_files(&film.title.id).await,
        (vec![film_path.to_owned()], 1)
    );
    assert_eq!(
        h.not_found_files(&show.title.id).await,
        (vec![episode(1), episode(2)], 2)
    );
    assert_eq!(h.part_state(&film.title.id).await, [PartState::Available]);
    assert_eq!(
        h.part_state(&show.title.id).await,
        [PartState::Available; 3]
    );
    assert_eq!(
        (h.state(&film.title.id).await, h.state(&show.title.id).await),
        states
    );
    assert_eq!(h.world.open_warnings(WarningKind::FileGone).await, []);
    h.backlog_search_a_day(start).await;
    assert_eq!((h.indexer.searches(), h.taken()), (0, vec![]));

    // Back at its path, moved within its season, and still away: found, paired, gone.
    h.ask_before_dropping_more_than(100);
    std::fs::rename(outside.join("1"), films.join(episode(1))).unwrap();
    let renamed = "Copper Street (2019)/Season 01/Copper Street 1x02.mkv";
    std::fs::rename(outside.join("2"), films.join(renamed)).unwrap();
    let settled = h.scan().await;
    let scan = &settled.media_paths[&MediaPathId::new("films")];
    assert_eq!((scan.moved, scan.gone), (1, 1), "{settled:#?}");
    assert_eq!(h.not_found().await, none);
    assert_eq!(h.not_found_files(&show.title.id).await, (vec![], 0));
}

/// A Media path whose folder is missing, as a drive not mounted: every file in it is not
/// found until a scan of it succeeds.
#[tokio::test(start_paused = true)]
async fn a_missing_media_path_counts_its_files_not_found() {
    let h = Harness::new();
    let (film, part) = h
        .world
        .matched_film("Arrow Lake", 2019, "two", PartState::Missing, Some(120))
        .await;
    h.hold(part, FILM, "1080p").await;
    let (films, away) = (h.world.path("films"), h.world.path("away"));
    std::fs::rename(&films, &away).unwrap();
    assert!(h.engine.scan_library().await.is_err());
    assert_eq!(
        h.not_found_files(&film.title.id).await,
        (vec![FILM.to_owned()], 1)
    );
    assert_eq!(h.part_state(&film.title.id).await, [PartState::Available]);

    std::fs::rename(&away, &films).unwrap();
    h.scan().await;
    assert_eq!(h.not_found_files(&film.title.id).await, (vec![], 0));
}

/// An ended show, done with both episodes held, loses one: the Want reads Needs help, nothing
/// is fetched for either episode, and `remove`, which keeps a show with a file on disk,
/// leaves the gone episode unwanted and the Want Done again.
#[tokio::test(start_paused = true)]
async fn a_done_shows_deleted_episode_reads_needs_help_until_removed() {
    let h = Harness::new();
    let start = now();
    h.engine.follow(start).await;
    let want = h
        .world
        .matched_show("Copper Street", 2019, "two", &[(1, 1), (1, 2)], Some(60))
        .await;
    let title_id = want.title.id.clone();
    let id = title_id.clone();
    let parts = h.world.store.call(move |c| {
        c.execute(
            "UPDATE title SET body = json_set(body, '$.status', 'ended') WHERE id = ?1",
            [&id],
        )?;
        want::parts(c, &id)
    });
    let parts = parts.await.unwrap();
    let first = "Copper Street (2019)/Season 01/Copper Street - S01E01 1080p WEB-DL.mkv";
    let second = "Copper Street (2019)/Season 01/Copper Street - S01E02 1080p WEB-DL.mkv";
    h.hold(parts[0].id.clone(), first, "1080p").await;
    h.hold(parts[1].id.clone(), second, "1080p").await;
    assert_eq!(h.state(&title_id).await, Some(WantState::Available));

    h.delete(first);
    h.scan().await;
    let needs_help = json!("needs_help");
    let served = h.served_states(&want.id, &title_id).await;
    assert_eq!(served, [(); 4].map(|()| needs_help.clone()));
    h.backlog_search_a_day(start).await;
    let offered = ["S01E01", "S01E02"]
        .map(|episode| release(&format!("Copper.Street.{episode}.2160p.WEB-DL-GROUP"), 5));
    h.feed(start + DAY, offered.into()).await;
    assert_eq!((h.indexer.searches(), h.taken()), (0, vec![]));

    let answered = h.answer("remove").await;
    assert_eq!(answered["title_removed"], false, "{answered:#}");
    assert_eq!(h.state(&title_id).await, Some(WantState::Available));
    assert_eq!(
        h.part_state(&title_id).await,
        [PartState::Skipped, PartState::Available]
    );
    // Done again, its 1080p episode is not searched for better.
    h.backlog_search_a_day(start + 2 * DAY).await;
    assert_eq!(h.indexer.searches(), 0);
}

/// #2061: a held episode whose file a person deleted reads Needs help for its open
/// `file_gone`, which `want_get`'s `needs_help` names; the held one is not named.
#[tokio::test(start_paused = true)]
async fn want_get_names_the_file_gone_a_deleted_episode_needs_help_for() {
    let h = Harness::new();
    h.engine.follow(now()).await;
    let want = h
        .world
        .matched_show("Copper Street", 2019, "two", &[(1, 1), (1, 2)], Some(60))
        .await;
    let title_id = want.title.id.clone();
    let parts = h.world.store.call(move |c| want::parts(c, &title_id));
    let parts = parts.await.unwrap();
    let first = "Copper Street (2019)/Season 01/Copper Street - S01E01 1080p WEB-DL.mkv";
    let second = "Copper Street (2019)/Season 01/Copper Street - S01E02 2160p WEB-DL.mkv";
    h.hold(parts[0].id.clone(), first, "1080p").await;
    h.hold(parts[1].id.clone(), second, "2160p").await;
    let get = json!({ "want_id": want.id, "skipped": true });
    let got = h.call("want_get", get.clone()).await;
    assert_eq!(got["needs_help"], json!([]), "{got:#}");

    h.delete(first);
    h.scan().await;
    let gone = h.world.open_warnings(WarningKind::FileGone).await;
    let got = h.call("want_get", get).await;
    assert_eq!(
        got["needs_help"],
        json!([{
            "part_ids": [parts[0].id],
            "cause": { "from": "file_gone", "warning_id": gone[0].id },
        }]),
        "{got:#}"
    );
}

/// #2081: a `file_gone` carries no `want_id`, yet `warning_list` by `want_id` lists it: a
/// Want's Warnings are every open one about its Title.
#[tokio::test(start_paused = true)]
async fn a_wants_warnings_list_the_file_gone_about_its_title() {
    let h = Harness::new();
    h.engine.follow(now()).await;
    let want = h
        .world
        .matched_show("Copper Street", 2019, "two", &[(1, 1)], Some(60))
        .await;
    let title_id = want.title.id.clone();
    let parts = h.world.store.call(move |c| want::parts(c, &title_id));
    let parts = parts.await.unwrap();
    let file = "Copper Street (2019)/Season 01/Copper Street - S01E01 1080p WEB-DL.mkv";
    h.hold(parts[0].id.clone(), file, "1080p").await;
    h.delete(file);
    h.scan().await;
    let gone = h.world.open_warnings(WarningKind::FileGone).await;
    let listed = h.call("warning_list", json!({ "want_id": want.id })).await;
    let ids: Vec<&Value> = listed["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| &w["id"])
        .collect();
    assert_eq!(ids, [&json!(gone[0].id)], "{listed:#}");
}

/// The deleted file of a done film put back: the next scan closes its `file_gone` and the
/// Want is `available` again, `want_fulfilled` logged once more.
#[tokio::test(start_paused = true)]
async fn a_done_films_file_put_back_reads_done_again() {
    let h = Harness::new();
    let start = now();
    h.engine.follow(start).await;
    let (want, part) = h
        .world
        .matched_film("Arrow Lake", 2019, "two", PartState::Missing, Some(120))
        .await;
    h.hold(part, FILM, "1080p").await;
    h.delete(FILM);
    h.scan().await;
    assert_eq!(h.state(&want.title.id).await, Some(WantState::NeedsHelp));

    h.write(FILM);
    h.scan().await;
    assert!(
        h.world
            .open_warnings(WarningKind::FileGone)
            .await
            .is_empty()
    );
    assert_eq!(h.state(&want.title.id).await, Some(WantState::Available));
    assert_eq!(h.events("want_fulfilled").await, 2);
    h.scan().await;
    assert_eq!(h.events("want_fulfilled").await, 2, "logged once");
    h.backlog_search_a_day(start).await;
    assert_eq!(h.indexer.searches(), 0);
}
