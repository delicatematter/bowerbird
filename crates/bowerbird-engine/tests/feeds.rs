//! Following Feeds, searching and combing, on a clock the tests move.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use bowerbird_core::fake::{
    FakeContainerReader, FakeDownloadClient, FakeMatcher, FakeMetadataSource, FakePlacer,
};
use bowerbird_core::id::{IndexerId, LibraryId, PartId, ProfileId, ReleaseId, RootId, WantId};
use bowerbird_core::plugin::{FeedPage, IndexerProtocol, PageToken, SearchQuery};
use bowerbird_core::{
    DownloadLink, ErrorKind, Event, EventBus, ExternalIds, Kind, Library, OperationError, Profile,
    Release, Root, Scope, Storage,
};
use bowerbird_engine::{
    DownloadSettings, Engine, EngineSettings, Feed, IndexerSettings, Indexers, Plugins,
};
use bowerbird_library::PlacementScript;
use bowerbird_rules::Profiles;
use bowerbird_script::ScriptHost;
use bowerbird_store::want::{self, NewWant};
use bowerbird_store::{Store, StoreSettings, WantSettings};
use futures::FutureExt as _;
use futures::future::BoxFuture;
use tempfile::TempDir;
use tokio::sync::watch;

const MINUTE: i64 = 60;
const HOUR: i64 = 3600;
const PAGE: usize = 10;

/// A Torznab Indexer as the engine sees it: a Feed of `feed` newest first, in pages of
/// `PAGE`, and searches that find `found` whatever the query, or fail while `down`.
/// Counts both.
#[derive(Default)]
struct FakeFeed {
    has_feed: bool,
    feed: Mutex<Vec<Release>>,
    pages: Mutex<Vec<u32>>,
    searches: Mutex<Vec<SearchQuery>>,
    found: Mutex<Vec<Release>>,
    down: Mutex<bool>,
}

impl FakeFeed {
    fn new(has_feed: bool) -> Arc<Self> {
        Arc::new(Self {
            has_feed,
            ..Self::default()
        })
    }

    /// Newest last in `names`, as they appear.
    fn publish(&self, names: &[&str]) {
        let mut feed = self.feed.lock().unwrap();
        for name in names {
            feed.insert(0, release(name));
        }
    }

    fn searches(&self) -> usize {
        self.searches.lock().unwrap().len()
    }

    fn pages_read(&self) -> Vec<u32> {
        std::mem::take(&mut *self.pages.lock().unwrap())
    }
}

impl IndexerProtocol for FakeFeed {
    fn search<'a>(
        &'a self,
        query: &'a SearchQuery,
    ) -> BoxFuture<'a, Result<Vec<Release>, OperationError>> {
        self.searches.lock().unwrap().push(query.clone());
        let answer = if *self.down.lock().unwrap() {
            Err(OperationError::new(
                ErrorKind::Unavailable,
                "tracker is down",
            ))
        } else {
            Ok(self.found.lock().unwrap().clone())
        };
        futures::future::ready(answer).boxed()
    }

    fn has_feed(&self) -> bool {
        self.has_feed
    }

    fn feed_page<'a>(
        &'a self,
        next: Option<&'a PageToken>,
    ) -> BoxFuture<'a, Result<FeedPage, OperationError>> {
        let page = next.map_or(0, PageToken::as_number);
        self.pages.lock().unwrap().push(page);
        let feed = self.feed.lock().unwrap();
        let start = page as usize * PAGE;
        let found = feed.iter().skip(start).take(PAGE).cloned().collect();
        futures::future::ready(Ok(FeedPage::numbered(page, found))).boxed()
    }
}

fn release(name: &str) -> Release {
    let indexer = IndexerId::new("tracker");
    Release {
        id: ReleaseId::of(&indexer, name),
        indexer_id: indexer,
        name: name.into(),
        link: DownloadLink::marked(
            "magnet:?xt=urn:btih:secret",
            &bowerbird_core::Access::default(),
        ),
        bytes: Some(1),
        seeders: Some(5),
        peers: None,
        published_at: None,
        categories: vec![2000],
        ids: ExternalIds::default(),
        info_url: None,
    }
}

/// `hd`: web-dl only, chosen at once.
fn profiles() -> Profiles {
    let hd: Profile = serde_json::from_value(serde_json::json!({
        "levels": [{ "resolution": "any" }],
        "except": r#"quality.source != "web_dl""#,
        "choose_after_hours": 0,
    }))
    .unwrap();
    let (_, config) = watch::channel(Arc::new(BTreeMap::from([(ProfileId::new("hd"), hd)])));
    Profiles::new(config, &Arc::new(ScriptHost::new(Default::default())))
}

struct Harness {
    dir: TempDir,
    store: Store,
    bus: EventBus,
    client: Arc<FakeDownloadClient>,
    indexer: Arc<FakeFeed>,
    engine: Engine,
}

fn settings() -> IndexerSettings {
    IndexerSettings {
        feed_max_pages: 3,
        ..IndexerSettings::default()
    }
}

fn harness(indexer: Arc<FakeFeed>) -> Harness {
    let dir = TempDir::new().unwrap();
    let store = Store::new(
        StoreSettings {
            path: dir.path().join("bowerbird.db"),
        },
        &[bowerbird_engine::MIGRATIONS, bowerbird_library::MIGRATIONS],
    );
    let bus = EventBus::default();
    let client = Arc::new(FakeDownloadClient::default());
    let engine = engine(&dir, &store, &bus, &client, &indexer);
    Harness {
        dir,
        store,
        bus,
        client,
        indexer,
        engine,
    }
}

/// A fresh Engine over the same store: a restart.
fn engine(
    dir: &TempDir,
    store: &Store,
    bus: &EventBus,
    client: &Arc<FakeDownloadClient>,
    indexer: &Arc<FakeFeed>,
) -> Engine {
    let protocol: Arc<dyn IndexerProtocol> = indexer.clone();
    let all = BTreeMap::from([(IndexerId::new("tracker"), protocol)]);
    engine_with(dir, store, bus, client, Arc::new(move || all.clone()))
}

fn engine_with(
    dir: &TempDir,
    store: &Store,
    bus: &EventBus,
    client: &Arc<FakeDownloadClient>,
    indexers: Arc<dyn Indexers>,
) -> Engine {
    let plugins = Plugins {
        metadata_source: Arc::new(FakeMetadataSource::default()),
        indexers,
        profiles: profiles(),
        download_client: Some(client.clone()),
        processors: Vec::new(),
        matcher: Arc::new(FakeMatcher),
        container_reader: Arc::new(FakeContainerReader),
        placer: Arc::new(FakePlacer::default()),
    };
    let library = Library {
        roots: BTreeMap::from([(
            RootId::new("films"),
            Root {
                path: PathBuf::from("/films"),
                storage: Storage::default(),
            },
        )]),
        default_root: RootId::new("films"),
        placement_script: String::new(),
        naming: Default::default(),
        max_gone_percent: 10,
        scan_interval_hours: 6.0,
        auto_import: true,
        adopted_profile: None,
        adopted_follow: false,
    };
    let items = BTreeMap::from([(LibraryId::new(Library::ID), library)]);
    let scripts = Arc::new(ScriptHost::new(Default::default()));
    let placement = PlacementScript::new(&scripts, watch::channel(Arc::new(items)).1);
    let engine_settings = EngineSettings {
        shadow: false,
        workspace_dir: dir.path().join("workspaces"),
        start_spacing_seconds: 1,
        place_unchecked: true,
        ..EngineSettings::default()
    };
    Engine::new(
        engine_settings,
        DownloadSettings::default(),
        WantSettings::default(),
        settings(),
        store.clone(),
        bus.clone(),
        plugins,
        placement,
    )
}

impl Harness {
    /// A film Want, matched: one missing Part.
    async fn wanted(&self, name: &str, year: u16) -> WantId {
        let bus = self.bus.clone();
        let name = name.to_owned();
        self.store
            .call(move |c| {
                let want = want::add(
                    c,
                    &bus,
                    NewWant {
                        kind: Kind::Film,
                        name,
                        year: Some(year),
                        ids: ExternalIds::default(),
                        scope: Scope::default(),
                        profile_id: ProfileId::new("hd"),
                    },
                )?;
                c.execute(
                    "UPDATE want SET matched_at = '2026-12-11T00:00:00Z' WHERE id = ?1",
                    [&want.id],
                )?;
                c.execute(
                    "INSERT INTO part (id, title_id, state) VALUES (?1, ?2, 'missing')",
                    (PartId::generate(), &want.title.id),
                )?;
                Ok(want.id)
            })
            .await
            .unwrap()
    }

    async fn run(&self, now: i64) {
        run(&self.engine, &self.store, now).await;
    }

    async fn feed(&self) -> Feed {
        self.engine.feeds().await.unwrap().remove(0)
    }

    async fn jobs(&self) -> i64 {
        self.store
            .call(|c| Ok(c.query_row("SELECT count(*) FROM job", [], |r| r.get(0))?))
            .await
            .unwrap()
    }
}

/// Real now: the test clock starts here, as the store stamps a Job with its own clock.
fn now() -> i64 {
    bowerbird_core::date::now_seconds()
}

/// Schedules and runs every Job as far as it goes at `now`, and dates the Jobs that ended
/// to `now`, so the schedule reads them on the test's clock.
async fn run(engine: &Engine, store: &Store, now: i64) {
    let last = || {
        store.call(|c| {
            Ok(c.query_row("SELECT max(id) FROM job", [], |r| {
                r.get::<_, Option<String>>(0)
            })?)
        })
    };
    let before = last().await.unwrap();
    engine.schedule_at(now).await;
    engine.tick().await.unwrap();
    store
        .call(move |c| {
            c.execute(
                "UPDATE job SET updated_at = strftime('%Y-%m-%dT%H:%M:%SZ', ?1, 'unixepoch')
                 WHERE id > coalesce(?2, '') AND state != 'running'",
                (now, &before),
            )?;
            c.execute(
                "UPDATE part SET searched_at = strftime('%Y-%m-%dT%H:%M:%SZ', ?1, 'unixepoch')
                 WHERE id IN (SELECT part_id FROM job_part JOIN job ON job.id = job_id
                     WHERE job.id > coalesce(?2, '') AND job.state != 'running')",
                (now, before),
            )?;
            Ok(())
        })
        .await
        .unwrap();
}

/// An Indexer removed from Config leaves the next scrape's gauges (#251): each scrape sets
/// them into a fresh recorder, as `/metrics` does.
#[tokio::test]
async fn a_removed_indexer_leaves_the_next_scrape() {
    let h = harness(FakeFeed::new(true));
    let configured: Arc<Mutex<Vec<&'static str>>> = Arc::new(Mutex::new(vec!["tracker", "gone"]));
    let (ids, indexer) = (Arc::clone(&configured), Arc::clone(&h.indexer));
    let indexers: Arc<dyn Indexers> = Arc::new(move || {
        let ids = ids.lock().unwrap().clone();
        ids.into_iter()
            .map(|id| {
                let protocol: Arc<dyn IndexerProtocol> = indexer.clone();
                (IndexerId::new(id), protocol)
            })
            .collect::<BTreeMap<_, _>>()
    });
    let engine = engine_with(&h.dir, &h.store, &h.bus, &h.client, indexers);
    let scrape = || async {
        let recorder = metrics_exporter_prometheus::PrometheusBuilder::new().build_recorder();
        let handle = recorder.handle();
        engine.set_gauges(Arc::new(recorder)).await.unwrap();
        handle.render()
    };

    let before = scrape().await;
    assert!(
        before.contains(r#"bowerbird_indexer_failing{indexer="gone"} 0"#),
        "{before}"
    );
    configured.lock().unwrap().retain(|id| *id != "gone");
    let after = scrape().await;
    assert!(
        after.contains(r#"bowerbird_indexer_failing{indexer="tracker"} 0"#),
        "{after}"
    );
    assert!(!after.contains(r#"indexer="gone""#), "{after}");
}

#[tokio::test]
async fn a_wanted_film_comes_from_the_feed_with_no_search() {
    let h = harness(FakeFeed::new(true));
    h.indexer.publish(&["Old.Film.2001.1080p.WEB-DL-X"]);
    let start = now();
    h.engine.follow(start).await;
    assert_eq!(h.feed().await.seen, 1, "the first poll reads the head");
    h.indexer.pages_read();

    h.wanted("Dune", 2021).await;
    h.run(start).await;
    assert_eq!(h.indexer.searches(), 1, "searched once, when wanted");

    h.indexer.publish(&[
        "Nobody.Asked.2020.1080p.WEB-DL-X",
        "Dune.2021.CAM-X",
        "Dune.2021.1080p.WEB-DL-GROUP",
    ]);
    h.engine.follow(start + 5 * MINUTE).await;
    assert!(
        h.indexer.pages_read().is_empty(),
        "not due before its interval"
    );
    h.engine.follow(start + 15 * MINUTE).await;
    let feed = h.feed().await;
    assert_eq!((feed.seen, feed.matched), (3, 1), "{feed:?}");
    h.engine.tick().await.unwrap();
    let added: Vec<String> = h.client.added().into_iter().map(|r| r.name).collect();
    assert_eq!(added, ["Dune.2021.1080p.WEB-DL-GROUP"]);
    assert_eq!(
        h.indexer.searches(),
        1,
        "the Feed's Releases were judged, not searched"
    );

    // The same Releases again, under a new head: none is judged twice.
    h.indexer.publish(&["Another.2019.1080p.WEB-DL-X"]);
    h.engine.follow(start + 30 * MINUTE).await;
    let feed = h.feed().await;
    assert_eq!((feed.seen, feed.matched), (1, 0));
    assert_eq!(h.jobs().await, 2, "the search and the Feed's Job");
}

#[tokio::test]
async fn a_poll_pages_back_to_its_cursor_and_a_gap_opens_past_the_bound() {
    let h = harness(FakeFeed::new(true));
    let mut events = h.bus.subscribe();
    let names: Vec<String> = (0..500)
        .map(|n| format!("Filler.{n}.2020.720p-X"))
        .collect();
    let name = |n: usize| names[n].as_str();
    h.indexer.publish(&[name(0), name(1)]);
    let start = now();
    h.engine.follow(start).await;
    assert_eq!(
        h.indexer.pages_read(),
        [0],
        "a first poll has no Cursor to page to"
    );

    let batch: Vec<&str> = (2..17).map(name).collect();
    h.indexer.publish(&batch);
    h.engine.follow(start + 15 * MINUTE).await;
    assert_eq!(
        h.indexer.pages_read(),
        [0, 1],
        "15 new: back to the Cursor on page 2"
    );
    let feed = h.feed().await;
    assert_eq!((feed.seen, feed.gap_open), (15, false));

    let batch: Vec<&str> = (17..67).map(name).collect();
    h.indexer.publish(&batch);
    h.engine.follow(start + 30 * MINUTE).await;
    assert_eq!(h.indexer.pages_read(), [0, 1, 2], "stops at feed_max_pages");
    let feed = h.feed().await;
    assert_eq!((feed.seen, feed.gap_open), (30, true), "{feed:?}");
    let gap = std::iter::from_fn(|| events.try_recv().ok())
        .find(|logged| matches!(logged.event, Event::FeedGap { .. }));
    let Some(Event::FeedGap {
        indexer_id,
        pages,
        since,
    }) = gap.map(|l| l.event)
    else {
        panic!("no feed_gap Event");
    };
    assert_eq!((indexer_id.as_str(), pages), ("tracker", 3));
    assert!(since.is_some(), "the last complete poll");
}

#[tokio::test]
async fn without_a_feed_missing_parts_are_searched_daily() {
    let h = harness(FakeFeed::new(false));
    h.wanted("Dune", 2021).await;
    let start = now();
    h.run(start).await;
    assert_eq!(h.indexer.searches(), 1, "once when wanted");
    h.engine.follow(start).await;
    assert!(h.indexer.pages_read().is_empty(), "no Feed to poll");
    h.run(start + 23 * HOUR).await;
    assert_eq!(h.indexer.searches(), 1, "not again within the day");
    h.run(start + 24 * HOUR + MINUTE).await;
    assert_eq!(h.indexer.searches(), 2, "again after a day");
}

#[tokio::test]
async fn with_a_feed_the_comb_searches_slowly_oldest_first() {
    let h = harness(FakeFeed::new(true));
    for (name, year) in [("Alien", 1979), ("Dune", 2021), ("Up", 2009)] {
        h.wanted(name, year).await;
    }
    let start = now();
    h.engine.follow(start).await;
    h.run(start).await;
    assert_eq!(h.indexer.searches(), 3, "each once, when wanted");

    // A day on: every Part is due for the comb, one per 15 minutes.
    let day = start + 24 * HOUR + MINUTE;
    for offset in (0..HOUR).step_by(30) {
        h.run(day + offset).await;
    }
    let searched = h.indexer.searches.lock().unwrap().clone();
    let combed: Vec<&str> = searched[3..].iter().map(|q| q.name.as_str()).collect();
    assert_eq!(
        combed,
        ["Alien", "Dune", "Up"],
        "oldest searched first, four an hour"
    );
    for offset in (HOUR..2 * HOUR).step_by(30) {
        h.run(day + offset).await;
    }
    assert_eq!(h.indexer.searches(), 6, "nothing more within its rest");
}

#[tokio::test]
async fn a_restart_after_a_long_gap_combs_everything_missing_soon_but_gradually() {
    let h = harness(FakeFeed::new(true));
    let names = ["Alien", "Arrival", "Dune", "Heat", "Up"];
    for name in names {
        h.wanted(name, 2000).await;
    }
    let start = now();
    h.run(start).await;
    assert_eq!(h.indexer.searches(), 5);
    h.indexer.publish(&["Head.2020.720p-X"]);
    h.engine.follow(start + MINUTE).await;

    // Down for a few hours while the Feed moved far past one poll's pages.
    let fillers: Vec<String> = (0..100)
        .map(|n| format!("Filler.{n}.2020.720p-X"))
        .collect();
    let fillers: Vec<&str> = fillers.iter().map(String::as_str).collect();
    h.indexer.publish(&fillers);
    let restarted = engine(&h.dir, &h.store, &h.bus, &h.client, &h.indexer);
    let back = start + 5 * HOUR;
    restarted.follow(back).await;
    let feed = restarted.feeds().await.unwrap().remove(0);
    assert!(feed.gap_open, "{feed:?}");

    for offset in (0..10 * MINUTE).step_by(30) {
        run(&restarted, &h.store, back + offset).await;
    }
    assert_eq!(
        h.indexer.searches(),
        10,
        "each again within ten minutes, one per two"
    );
    let searched = h.indexer.searches.lock().unwrap().clone();
    let times: Vec<&str> = searched[5..].iter().map(|q| q.name.as_str()).collect();
    assert_eq!(times, names, "oldest searched first");
}

/// A Part nothing finds, one whose every Release is rejected, and both through a week of
/// the Indexer down, over thirty days of the comb: one Job each that counts its searches,
/// and the last search's time moves (#314).
#[tokio::test]
async fn a_month_of_finding_nothing_keeps_one_job_per_part() {
    let h = harness(FakeFeed::new(true));
    *h.indexer.found.lock().unwrap() = vec![release("Alien.1979.CAM-X")];
    let dune = h.wanted("Dune", 2021).await;
    let alien = h.wanted("Alien", 1979).await;
    let start = now();
    h.engine.follow(start).await;
    h.run(start).await;
    let mut last = None;
    for day in 1..=30 {
        *h.indexer.down.lock().unwrap() = (10..17).contains(&day);
        let at = start + day * 24 * HOUR + MINUTE;
        for offset in (0..HOUR).step_by(15 * 60) {
            h.run(at + offset).await;
        }
        let searched = h.searched_at(&dune).await;
        assert_ne!(searched, last, "day {day}: the last search moved");
        last = searched;
    }
    assert_eq!(h.indexer.searches(), 62, "each searched once a day");
    let jobs: Vec<(String, u32)> = h
        .store
        .call(|c| {
            let mut statement = c.prepare("SELECT state, searches FROM job ORDER BY id")?;
            let rows = statement.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })
        .await
        .unwrap();
    assert_eq!(
        jobs,
        [("failed".to_owned(), 31), ("failed".to_owned(), 31)],
        "one Job per Part"
    );
    let steps: i64 = h
        .store
        .call(|c| Ok(c.query_row("SELECT count(*) FROM step_result", [], |r| r.get(0))?))
        .await
        .unwrap();
    assert!(steps <= 6, "only the last search's step results: {steps}");
    let (searched, due) = h.search_times(&alien).await;
    // The comb takes Dune, then Alien a spacing (15 minutes) later.
    let last = start + 30 * 24 * HOUR + MINUTE + 15 * MINUTE;
    assert_eq!(searched, Some(bowerbird_core::date::timestamp(last)));
    assert_eq!(due, Some(bowerbird_core::date::timestamp(last + 24 * HOUR)));
}

impl Harness {
    async fn searched_at(&self, want_id: &WantId) -> Option<String> {
        self.search_times(want_id).await.0
    }

    /// The Want's `searched_at` and `comb_due_at`, as `want_get` gives them.
    async fn search_times(&self, want_id: &WantId) -> (Option<String>, Option<String>) {
        let id = want_id.clone();
        self.store
            .call(move |c| {
                let mut want = want::get(c, &id)?;
                want::with_search_times(c, &mut want, false, 24 * HOUR)?;
                Ok((want.searched_at, want.comb_due_at))
            })
            .await
            .unwrap()
    }
}
