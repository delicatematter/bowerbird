//! Choosing among Releases as docs/architecture/choosing.md says, by its examples: each
//! through the Feed and through a search, on a clock the tests move.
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
use bowerbird_core::id::{
    IndexerId, LibraryId, MediaFileId, PartId, ProfileId, ReleaseId, RootId, TitleId,
};
use bowerbird_core::plugin::{
    ClientDownloadId, DownloadFile, FeedPage, IndexerProtocol, PageToken, SearchQuery,
};
use bowerbird_core::{
    DownloadLink, EventBus, ExternalIds, Kind, Library, OperationError, Profile, Release, Root,
    Scope, Storage, Want, date,
};
use bowerbird_engine::{
    DownloadSettings, Engine, EngineSettings, IndexerSettings, Indexers, Plugins,
};
use bowerbird_library::PlacementScript;
use bowerbird_rules::Profiles;
use bowerbird_script::ScriptHost;
use bowerbird_store::want::{self, NewWant};
use bowerbird_store::{Store, StoreSettings, WantSettings};
use futures::FutureExt as _;
use futures::future::BoxFuture;
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::sync::watch;

const MINUTE: i64 = 60;
const HOUR: i64 = 3600;
const WEEK: i64 = 7 * 24 * HOUR;
const GB: u64 = 1_000_000_000;

/// choosing.md's Level: a two-hour film meets it at 20 to 60 GB, on target at 36 to 44.
fn uhd() -> Value {
    json!({"resolution": "2160p", "min_gb_per_hour": 10, "max_gb_per_hour": 30,
           "target_gb_per_hour": 20})
}

fn profile(levels: Value, choose_after_hours: f64) -> Value {
    json!({"levels": levels, "tolerance_percent": 10, "choose_after_hours": choose_after_hours})
}

/// One Indexer: what it has published so far is both its Feed, newest first, and what any
/// search finds.
#[derive(Default)]
struct Tracker {
    published: Mutex<Vec<Release>>,
}

impl Tracker {
    fn publish(&self, release: Release) {
        self.published.lock().unwrap().insert(0, release);
    }
}

impl IndexerProtocol for Tracker {
    fn search<'a>(
        &'a self,
        _: &'a SearchQuery,
    ) -> BoxFuture<'a, Result<Vec<Release>, OperationError>> {
        futures::future::ready(Ok(self.published.lock().unwrap().clone())).boxed()
    }

    fn has_feed(&self) -> bool {
        true
    }

    fn feed_page<'a>(
        &'a self,
        next: Option<&'a PageToken>,
    ) -> BoxFuture<'a, Result<FeedPage, OperationError>> {
        let page = next.map_or(0, PageToken::as_number);
        let found = if page == 0 {
            self.published.lock().unwrap().clone()
        } else {
            Vec::new()
        };
        futures::future::ready(Ok(FeedPage::numbered(page, found))).boxed()
    }
}

/// `Dune.2021.2160p.BluRay-{group}` of `gb` GB, published at `at`.
fn offer(group: &str, resolution: &str, gb: u64, at: i64) -> Release {
    let indexer = IndexerId::new("tracker");
    let name = format!("Dune.2021.{resolution}.BluRay.x265-{group}");
    Release {
        id: ReleaseId::of(&indexer, &name),
        indexer_id: indexer,
        name,
        link: DownloadLink::marked(
            "magnet:?xt=urn:btih:secret",
            &bowerbird_core::Access::default(),
        ),
        bytes: Some(gb * GB),
        seeders: Some(5),
        peers: None,
        published_at: Some(date::timestamp(at)),
        categories: vec![2000],
        ids: ExternalIds::default(),
        info_url: None,
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Way {
    /// Releases arrive by the Feed alone.
    Feed,
    /// Releases are found by searching for the Title.
    Search,
}

struct Harness {
    dir: TempDir,
    store: Store,
    bus: EventBus,
    client: Arc<FakeDownloadClient>,
    tracker: Arc<Tracker>,
    /// Profiles by id; Dune has `p`.
    profiles: Value,
    shadow: bool,
    engine: Engine,
    title_id: TitleId,
    way: Way,
}

impl Harness {
    async fn new(way: Way, profile: Value, shadow: bool) -> Self {
        Self::with_profiles(way, json!({ "p": profile }), shadow).await
    }

    async fn with_profiles(way: Way, profiles: Value, shadow: bool) -> Self {
        let dir = TempDir::new().unwrap();
        std::fs::create_dir_all(dir.path().join("films")).unwrap();
        let store = Store::new(
            StoreSettings {
                path: dir.path().join("bowerbird.db"),
            },
            &[bowerbird_engine::MIGRATIONS, bowerbird_library::MIGRATIONS],
        );
        let bus = EventBus::default();
        let client = Arc::new(FakeDownloadClient::default());
        let tracker = Arc::new(Tracker::default());
        let engine = engine(&dir, &store, &bus, &client, &tracker, &profiles, shadow);
        let title_id = wanted(&store, &bus).await;
        Self {
            dir,
            store,
            bus,
            client,
            tracker,
            profiles,
            shadow,
            engine,
            title_id,
            way,
        }
    }

    /// A fresh Engine over the same store: a restart.
    fn restart(&mut self) {
        self.engine = engine(
            &self.dir,
            &self.store,
            &self.bus,
            &self.client,
            &self.tracker,
            &self.profiles,
            self.shadow,
        );
    }

    /// The film's file on disk: `gb` GB of `resolution`.
    async fn hold(&self, resolution: &str, gb: u64) {
        let quality = json!({"source": "blu_ray", "resolution": resolution}).to_string();
        let bytes = i64::try_from(gb * GB).unwrap();
        self.store
            .call(move |c| {
                c.execute("UPDATE part SET state = 'available'", [])?;
                c.execute("UPDATE media_file SET replaced_by = id", [])?;
                c.execute(
                    "INSERT INTO media_file (id, part_id, root_id, path, bytes, quality)
                     SELECT ?1, id, 'films', 'Dune (2021)/Dune (2021).mkv', ?2, ?3 FROM part",
                    (MediaFileId::generate(), bytes, quality),
                )?;
                Ok(())
            })
            .await
            .unwrap();
    }

    /// Releases published at `now`, then the worker at `now`: a Feed poll or a search,
    /// and every Job as far as it goes.
    async fn at(&self, now: i64, releases: Vec<Release>) {
        let new = !releases.is_empty();
        for release in releases {
            self.tracker.publish(release);
        }
        match self.way {
            Way::Feed => {
                self.engine.follow(now).await;
            }
            Way::Search if new => {
                // A Part already in a Job is not searched again; that is no failure here.
                let _ = self.engine.search_title(self.title_id.clone()).await;
            }
            Way::Search => {}
        }
        self.tick(now).await;
    }

    async fn tick(&self, now: i64) {
        self.engine.tick_at(now).await.unwrap();
        self.engine.tick_at(now).await.unwrap();
    }

    /// The names sent to the download client, in order.
    fn taken(&self) -> Vec<String> {
        self.client
            .added()
            .into_iter()
            .map(|release| release.name)
            .collect()
    }

    /// Places the last download, `gb` GB, and records that size, which the fake placer
    /// does not report.
    async fn place(&self, now: i64, gb: u64) {
        let n = self.client.added().len();
        self.client.complete(
            &ClientDownloadId::new(format!("fake-{n}")),
            vec![DownloadFile {
                path: PathBuf::from("/downloads/Dune/dune.mkv"),
                bytes: gb * GB,
            }],
        );
        self.tick(now).await;
        let bytes = i64::try_from(gb * GB).unwrap();
        self.store
            .call(move |c| {
                c.execute("UPDATE media_file SET bytes = ?1", [bytes])?;
                Ok(())
            })
            .await
            .unwrap();
        assert_eq!(self.jobs("succeeded").await, 1, "placed");
    }

    async fn jobs(&self, state: &str) -> i64 {
        let state = state.to_owned();
        self.store
            .call(move |c| {
                Ok(
                    c.query_row("SELECT count(*) FROM job WHERE state = ?1", [state], |r| {
                        r.get(0)
                    })?,
                )
            })
            .await
            .unwrap()
    }

    /// When the collecting Job chooses, Unix seconds.
    async fn choose_at(&self) -> Option<i64> {
        self.store
            .call(|c| {
                Ok(c.query_row(
                    "SELECT max(unixepoch(choose_at)) FROM job WHERE state = 'running'",
                    [],
                    |r| r.get(0),
                )?)
            })
            .await
            .unwrap()
    }

    async fn collected(&self) -> i64 {
        self.store
            .call(|c| Ok(c.query_row("SELECT count(*) FROM collected_release", [], |r| r.get(0))?))
            .await
            .unwrap()
    }

    /// `want_set` to `profile_id`, as the Want page does; the Want it answers.
    async fn set_profile(&self, profile_id: &str) -> Want {
        let want_id: String = self
            .store
            .call(|c| {
                Ok(c.query_row(
                    "SELECT json_extract(payload, '$.want.id') FROM event
                     WHERE name = 'want_added'",
                    [],
                    |r| r.get(0),
                )?)
            })
            .await
            .unwrap();
        let mut registry = bowerbird_core::Registry::default();
        bowerbird_engine::register(&mut registry, &self.engine, &self.store).unwrap();
        let context = bowerbird_core::CallContext {
            caller: bowerbird_core::Caller::Local,
        };
        let input = json!({ "want_id": want_id, "profile_id": profile_id });
        let output = registry.call(context, "want_set", input).await.unwrap();
        serde_json::from_value(output).unwrap()
    }

    /// What the last `want_changed` says the change did.
    async fn last_change(&self) -> String {
        self.store
            .call(|c| {
                Ok(c.query_row(
                    "SELECT json_extract(payload, '$.change') FROM event
                     WHERE name = 'want_changed' ORDER BY seq DESC LIMIT 1",
                    [],
                    |r| r.get(0),
                )?)
            })
            .await
            .unwrap()
    }

    /// The Want as its page shows it.
    async fn want(&self) -> Want {
        let title_id = self.title_id.clone();
        self.store
            .call(move |c| {
                let mut want = want::of_title(c, &title_id)?.unwrap();
                want::with_collecting(c, std::slice::from_mut(&mut want))?;
                Ok(want)
            })
            .await
            .unwrap()
    }
}

/// A film Want for Dune (2021), matched, of two hours.
async fn wanted(store: &Store, bus: &EventBus) -> TitleId {
    let bus = bus.clone();
    store
        .call(move |c| {
            let want = want::add(
                c,
                &bus,
                NewWant {
                    kind: Kind::Film,
                    name: "Dune".into(),
                    year: Some(2021),
                    ids: ExternalIds::default(),
                    scope: Scope::default(),
                    profile_id: ProfileId::new("p"),
                },
            )?;
            c.execute(
                "UPDATE want SET matched_at = '2026-12-11T00:00:00Z' WHERE id = ?1",
                [&want.id],
            )?;
            c.execute(
                "INSERT INTO part (id, title_id, state, running_minutes)
                 VALUES (?1, ?2, 'missing', 120)",
                (PartId::generate(), &want.title.id),
            )?;
            Ok(want.title.id)
        })
        .await
        .unwrap()
}

fn engine(
    dir: &TempDir,
    store: &Store,
    bus: &EventBus,
    client: &Arc<FakeDownloadClient>,
    tracker: &Arc<Tracker>,
    profiles: &Value,
    shadow: bool,
) -> Engine {
    let protocol: Arc<dyn IndexerProtocol> = tracker.clone();
    let all = BTreeMap::from([(IndexerId::new("tracker"), protocol)]);
    let indexers: Arc<dyn Indexers> = Arc::new(move || all.clone());
    let profiles: BTreeMap<ProfileId, Profile> = serde_json::from_value(profiles.clone()).unwrap();
    let (_, config) = watch::channel(Arc::new(profiles));
    let scripts = Arc::new(ScriptHost::new(Default::default()));
    let plugins = Plugins {
        metadata_source: Arc::new(FakeMetadataSource::default()),
        indexers,
        profiles: Profiles::new(config, &scripts),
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
                path: dir.path().join("films"),
                storage: Storage::default(),
            },
        )]),
        default_root: RootId::new("films"),
        placement_script: String::new(),
        naming: Default::default(),
        max_gone_percent: 10,
        auto_import: true,
        adopted_profile: None,
        adopted_follow: false,
    };
    let items = BTreeMap::from([(LibraryId::new(Library::ID), library)]);
    let placement = PlacementScript::new(&scripts, watch::channel(Arc::new(items)).1);
    Engine::new(
        EngineSettings {
            shadow,
            workspace_dir: dir.path().join("workspaces"),
            start_spacing_seconds: 0,
            place_unchecked: true,
            ..EngineSettings::default()
        },
        DownloadSettings::default(),
        WantSettings::default(),
        IndexerSettings::default(),
        store.clone(),
        bus.clone(),
        plugins,
        placement,
    )
}

/// Real now: the store stamps Jobs with its own clock, so the test clock starts here.
fn now() -> i64 {
    date::now_seconds()
}

/// One example: what is held, the Releases by when they appear (seconds from the start),
/// and the group that is taken, if any. Run each way, the clock moving past every
/// Release's choosing.
async fn example(
    levels: Value,
    held: Option<(&str, u64)>,
    offers: &[(&str, &str, u64, i64)],
    taken: Option<&str>,
) {
    for way in [Way::Feed, Way::Search] {
        let h = Harness::new(way, profile(levels.clone(), 1.0), false).await;
        if let Some((resolution, gb)) = held {
            h.hold(resolution, gb).await;
        }
        let start = now();
        let mut times: Vec<i64> = offers
            .iter()
            .flat_map(|&(.., at)| [at, at + 30 * MINUTE, at + HOUR + MINUTE, at + 2 * HOUR])
            .collect();
        times.sort_unstable();
        times.dedup();
        for at in times {
            let releases = offers
                .iter()
                .filter(|offered| offered.3 == at)
                .map(|&(group, resolution, gb, _)| offer(group, resolution, gb, start + at))
                .collect();
            h.at(start + at, releases).await;
        }
        let want: Vec<String> = taken
            .map(|group| {
                let (_, resolution, ..) = offers.iter().find(|o| o.0 == group).unwrap();
                format!("Dune.2021.{resolution}.BluRay.x265-{group}")
            })
            .into_iter()
            .collect();
        assert_eq!(h.taken(), want, "{way:?}: {offers:?}");
        assert_eq!(h.collected().await, 0, "{way:?}: nothing left collected");
    }
}

#[tokio::test]
async fn neither_on_target_at_the_same_distance_the_larger_wins() {
    example(
        json!([uhd()]),
        None,
        &[("A", "2160p", 35, 0), ("B", "2160p", 45, 0)],
        Some("B"),
    )
    .await;
}

#[tokio::test]
async fn on_target_beats_closer_to_nothing() {
    example(
        json!([uhd()]),
        None,
        &[("A", "2160p", 36, 0), ("B", "2160p", 45, 0)],
        Some("A"),
    )
    .await;
}

#[tokio::test]
async fn over_the_max_is_never_taken_however_long_the_wait() {
    example(
        json!([uhd()]),
        None,
        &[("A", "2160p", 120, 0), ("B", "2160p", 120, WEEK)],
        None,
    )
    .await;
}

#[tokio::test]
async fn over_the_max_then_one_that_meets_it_a_week_later() {
    example(
        json!([uhd()]),
        None,
        &[("A", "2160p", 120, 0), ("B", "2160p", 26, WEEK)],
        Some("B"),
    )
    .await;
}

#[tokio::test]
async fn a_file_on_target_is_never_replaced_within_its_level() {
    example(
        json!([uhd()]),
        Some(("2160p", 42)),
        &[("A", "2160p", 41, 0)],
        None,
    )
    .await;
}

#[tokio::test]
async fn a_file_off_target_is_replaced_by_one_on_target() {
    example(
        json!([uhd()]),
        Some(("2160p", 26)),
        &[("A", "2160p", 39, 0)],
        Some("A"),
    )
    .await;
}

#[tokio::test]
async fn closer_but_still_off_target_replaces_nothing() {
    example(
        json!([uhd()]),
        Some(("2160p", 26)),
        &[("A", "2160p", 30, 0)],
        None,
    )
    .await;
}

#[tokio::test]
async fn a_higher_level_replaces_a_lower_once_choosing_time_passed() {
    let levels = json!([uhd(), {"resolution": "1080p", "min_gb_per_hour": 2.5,
                                "max_gb_per_hour": 10, "target_gb_per_hour": 5}]);
    example(
        levels,
        Some(("1080p", 10)),
        &[("A", "2160p", 30, 0)],
        Some("A"),
    )
    .await;
}

/// Nothing is chosen before `choose_after_hours`; what arrives meanwhile is weighed too,
/// and the choice is counted from the first better Release.
#[tokio::test]
async fn it_collects_until_choose_after_hours_from_the_first_better_release() {
    for way in [Way::Feed, Way::Search] {
        let h = Harness::new(way, profile(json!([uhd()]), 1.0), false).await;
        let start = now();
        h.at(start, vec![offer("A", "2160p", 30, start)]).await;
        assert_eq!(h.taken(), Vec::<String>::new(), "{way:?}");
        assert_eq!(h.choose_at().await, Some(start + HOUR), "{way:?}");
        let later = start + 30 * MINUTE;
        h.at(later, vec![offer("B", "2160p", 40, later)]).await;
        assert_eq!(h.taken(), Vec::<String>::new(), "{way:?}");
        assert_eq!(
            h.choose_at().await,
            Some(start + HOUR),
            "{way:?}: not moved later"
        );
        let title_id = h.title_id.clone();
        let want = h
            .store
            .call(move |c| {
                let mut want = want::of_title(c, &title_id)?.unwrap();
                want::with_collecting(c, std::slice::from_mut(&mut want))?;
                Ok(want)
            })
            .await
            .unwrap();
        let [collecting] = want.collecting.as_slice() else {
            panic!("{way:?}: {:?}", want.collecting);
        };
        assert_eq!(collecting.choose_at, date::timestamp(start + HOUR));
        let (releases, best) = match way {
            Way::Feed => (2, "Dune.2021.2160p.BluRay.x265-B"),
            Way::Search => (1, "Dune.2021.2160p.BluRay.x265-A"),
        };
        assert_eq!(
            (
                collecting.releases,
                collecting.best.as_str(),
                collecting.level
            ),
            (releases, best, 1),
            "{way:?}: what the Want page shows"
        );
        h.at(start + HOUR - 1, Vec::new()).await;
        assert_eq!(h.taken(), Vec::<String>::new(), "{way:?}");
        h.at(start + HOUR, Vec::new()).await;
        match way {
            // The Feed hands B to the collecting Job.
            Way::Feed => assert_eq!(h.taken(), ["Dune.2021.2160p.BluRay.x265-B"]),
            // A search is not run again while collecting: only A was found.
            Way::Search => assert_eq!(h.taken(), ["Dune.2021.2160p.BluRay.x265-A"]),
        }
        assert_eq!(h.collected().await, 0, "{way:?}");
    }
}

#[tokio::test]
async fn choose_after_zero_chooses_at_once() {
    for way in [Way::Feed, Way::Search] {
        let h = Harness::new(way, profile(json!([uhd()]), 0.0), false).await;
        let start = now();
        h.at(start, vec![offer("A", "2160p", 30, start)]).await;
        assert_eq!(h.taken(), ["Dune.2021.2160p.BluRay.x265-A"], "{way:?}");
    }
}

/// A Release published long before the Want: its choosing time is past, so the search on
/// adding takes it at once.
#[tokio::test]
async fn a_want_added_after_the_release_chooses_at_once() {
    let h = Harness::new(Way::Search, profile(json!([uhd()]), 1.0), false).await;
    let start = now();
    h.at(start, vec![offer("A", "2160p", 30, start - WEEK)])
        .await;
    assert_eq!(h.taken(), ["Dune.2021.2160p.BluRay.x265-A"]);
}

#[tokio::test]
async fn a_restart_while_collecting_chooses_on_time() {
    for way in [Way::Feed, Way::Search] {
        let mut h = Harness::new(way, profile(json!([uhd()]), 1.0), false).await;
        let start = now();
        h.at(start, vec![offer("A", "2160p", 30, start)]).await;
        assert_eq!(h.collected().await, 1, "{way:?}");
        h.restart();
        h.at(start + HOUR, Vec::new()).await;
        assert_eq!(h.taken(), ["Dune.2021.2160p.BluRay.x265-A"], "{way:?}");
    }
}

/// In shadow mode the Job collects the same and, at choosing time, records what it would
/// take, with its Level.
#[tokio::test]
async fn in_shadow_mode_the_choice_is_recorded_at_choosing_time() {
    for way in [Way::Feed, Way::Search] {
        let h = Harness::new(way, profile(json!([uhd()]), 1.0), true).await;
        let start = now();
        h.at(start, vec![offer("A", "2160p", 30, start)]).await;
        assert_eq!(h.jobs("shadowed").await, 0, "{way:?}: still collecting");
        h.at(start + HOUR, Vec::new()).await;
        assert!(h.taken().is_empty(), "{way:?}");
        assert_eq!(h.jobs("shadowed").await, 1, "{way:?}");
        let title_id = h.title_id.clone();
        let would_take = h
            .store
            .call(move |c| want::would_take_quality(c, Some(&title_id), false))
            .await
            .unwrap();
        assert_eq!(would_take.len(), 1, "{way:?}");
        let level: String = h
            .store
            .call(|c| {
                Ok(c.query_row(
                    "SELECT json_extract(would_take, '$.level') FROM part",
                    [],
                    |r| r.get(0),
                )?)
            })
            .await
            .unwrap();
        assert_eq!(level, "level 1, 2160p", "{way:?}");
    }
}

/// choosing.md's two Levels of one resolution: a web release while it is all there is,
/// then the remux, which the first Level takes, weeks later.
#[tokio::test]
async fn two_levels_of_one_resolution_take_web_then_the_remux() {
    let levels = json!([
        {"resolution": "2160p", "min_gb_per_hour": 20, "max_gb_per_hour": 45,
         "target_gb_per_hour": 30},
        {"resolution": "2160p", "min_gb_per_hour": 6, "max_gb_per_hour": 15,
         "target_gb_per_hour": 9},
    ]);
    for way in [Way::Feed, Way::Search] {
        let h = Harness::new(way, profile(levels.clone(), 1.0), false).await;
        let start = now();
        h.at(start, vec![offer("WEB", "2160p", 18, start)]).await;
        h.at(start + HOUR, Vec::new()).await;
        assert_eq!(h.taken(), ["Dune.2021.2160p.BluRay.x265-WEB"], "{way:?}");
        h.place(start + HOUR, 18).await;
        let weeks = start + 3 * WEEK;
        h.at(weeks, vec![offer("REMUX", "2160p", 60, weeks)]).await;
        assert_eq!(h.taken().len(), 1, "{way:?}: collecting");
        h.at(weeks + HOUR, Vec::new()).await;
        assert_eq!(
            h.taken(),
            [
                "Dune.2021.2160p.BluRay.x265-WEB",
                "Dune.2021.2160p.BluRay.x265-REMUX"
            ],
            "{way:?}"
        );
    }
}

/// 36 GB is 18 GB/h, exactly 10 % under the target: on target, so it replaces a file
/// that is not.
#[tokio::test]
async fn the_edge_of_the_tolerance_is_on_target() {
    example(
        json!([uhd()]),
        Some(("2160p", 26)),
        &[("A", "2160p", 36, 0)],
        Some("A"),
    )
    .await;
}

/// `uhd` with its target at 15 GB/h, chosen after half an hour: a 30 GB film is on target.
fn lean() -> Value {
    profile(
        json!([{"resolution": "2160p", "min_gb_per_hour": 10, "max_gb_per_hour": 30,
                "target_gb_per_hour": 15}]),
        0.5,
    )
}

/// While collecting, a new Profile judges what was collected at once with its own Levels
/// and `choose_after_hours`, and the Want shows it straight away (#370).
#[tokio::test]
async fn a_profile_change_while_collecting_judges_again_and_moves_the_choice() {
    for way in [Way::Feed, Way::Search] {
        let profiles = json!({ "p": profile(json!([uhd()]), 1.0), "q": lean() });
        let h = Harness::with_profiles(way, profiles, false).await;
        let start = now();
        h.at(start, vec![offer("A", "2160p", 30, start)]).await;
        assert_eq!(h.choose_at().await, Some(start + HOUR), "{way:?}");
        let [before] = h.want().await.collecting.try_into().unwrap();
        assert!(!before.on_target, "{way:?}: 15 GB/h is off p's target");

        let want = h.set_profile("q").await;
        assert_eq!(want.title.profile_id, Some(ProfileId::new("q")), "{way:?}");
        let choose_at = start + 30 * MINUTE;
        assert_eq!(h.choose_at().await, Some(choose_at), "{way:?}");
        let [after] = h.want().await.collecting.try_into().unwrap();
        assert!(after.on_target, "{way:?}: on q's target");
        assert_eq!(after.choose_at, date::timestamp(choose_at), "{way:?}");
        assert_eq!(
            h.last_change().await,
            format!("profile p → q · choosing at {}", date::timestamp(choose_at)),
            "{way:?}"
        );

        h.tick(choose_at - 1).await;
        assert_eq!(h.taken(), Vec::<String>::new(), "{way:?}");
        h.tick(choose_at).await;
        assert_eq!(h.taken(), ["Dune.2021.2160p.BluRay.x265-A"], "{way:?}");
    }
}

/// A missing film is searched again at once under the new Profile, which takes what the
/// old one turned down.
#[tokio::test]
async fn a_profile_change_while_missing_searches_at_once() {
    let hd = json!([{"resolution": "1080p", "min_gb_per_hour": 2.5, "max_gb_per_hour": 10,
                     "target_gb_per_hour": 5}]);
    let profiles = json!({ "p": profile(json!([uhd()]), 1.0), "q": profile(hd, 1.0) });
    let h = Harness::with_profiles(Way::Search, profiles, false).await;
    let start = now();
    h.at(start, vec![offer("A", "1080p", 10, start - WEEK)])
        .await;
    assert_eq!(h.taken(), Vec::<String>::new(), "p takes no 1080p");
    assert_eq!(h.jobs("failed").await, 1);

    h.set_profile("q").await;
    assert_eq!(h.jobs("running").await, 1, "searching now");
    assert_eq!(h.last_change().await, "profile p → q · searching 1 missing");
    h.tick(start).await;
    assert_eq!(h.taken(), ["Dune.2021.1080p.BluRay.x265-A"]);
}

/// The Want is gone once its film is placed; a Profile picked on its page, still open,
/// goes to the Title instead of failing.
#[tokio::test]
async fn a_profile_picked_just_after_placing_goes_to_the_title() {
    let profiles = json!({ "p": profile(json!([uhd()]), 0.0), "q": lean() });
    let h = Harness::with_profiles(Way::Search, profiles, false).await;
    let start = now();
    h.at(start, vec![offer("A", "2160p", 30, start)]).await;
    h.place(start, 30).await;
    let title_id = h.title_id.clone();
    let gone = h
        .store
        .call(move |c| want::of_title(c, &title_id))
        .await
        .unwrap();
    assert!(gone.is_none(), "fulfilled");

    let want = h.set_profile("q").await;
    assert_eq!(want.title.profile_id, Some(ProfileId::new("q")));
    let title_id = h.title_id.clone();
    let title = h
        .store
        .call(move |c| want::title(c, &title_id))
        .await
        .unwrap();
    assert_eq!(title.profile_id, Some(ProfileId::new("q")));
}
