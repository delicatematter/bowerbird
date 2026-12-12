//! Season packs against single episodes (#325): a full season wins, but never for one
//! missing episode. Each case is a scripted run of Releases through the Feed, and through
//! search where that differs, on a clock the tests move.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use bowerbird_core::fake::FakeMetadataSource;
use bowerbird_core::fake::{FakeContainerReader, FakeDownloadClient, FakePlacer};
use bowerbird_core::id::{IndexerId, LibraryId, ProfileId, ReleaseId, RootId, WantId};
use bowerbird_core::plugin::{
    ClientDownloadId, DownloadFile, FeedPage, IndexerProtocol, PageToken, PartMetadata,
    ReleaseDates, SearchQuery, TitleMetadata,
};
use bowerbird_core::{
    DownloadLink, EventBus, ExternalIds, Kind, Library, OperationError, PartState, Profile,
    Release, Root, Scope, Storage,
};
use bowerbird_engine::{DownloadSettings, Engine, EngineSettings, IndexerSettings, Plugins};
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

/// One thing that happens, in order.
#[derive(Debug, Clone, Copy)]
enum Step {
    /// The Release shows up in the Feed; a Download it starts finishes and is placed.
    Feed(&'static str),
    /// Several show up in one poll of the Feed; Downloads finish.
    FeedTogether(&'static [&'static str]),
    /// It shows up in the Feed; a Download it starts is left running.
    FeedRunning(&'static str),
    /// Every running Download finishes and is placed.
    Finish,
    /// `want_search` finds these; Downloads finish.
    Search(&'static [&'static str]),
    /// A new Engine over the same store.
    Restart,
}

use Step::{Feed, FeedRunning, FeedTogether, Finish, Restart, Search};

/// A season of Severance followed for future episodes, under a Profile of 1080p web, then
/// 720p web. Release names leave out `Severance.` and `.WEB-DL-X`: `S10E01.1080p`.
struct Script {
    /// Episodes in season 10.
    episodes: u32,
    /// Episodes not aired yet.
    unaired: &'static [u32],
    /// Season 0 has one special, outside the Want: specials are not asked for by default.
    special: bool,
    /// Episodes in the Library before the script, placed from 1080p singles.
    held: &'static [u32],
    shadow: bool,
    steps: &'static [Step],
    /// What is downloaded, in order (in shadow mode, what `would_take_list` names).
    taken: &'static [&'static str],
}

/// The example of #325: five episodes; 1, 2, 4, 3, the full season, then 5.
const OPERATORS_EXAMPLE: &[Step] = &[
    Feed("S10E01.1080p"),
    Feed("S10E02.1080p"),
    Feed("S10E04.1080p"),
    Feed("S10E03.1080p"),
    Feed("S10.1080p"),
    Feed("S10E05.1080p"),
];

const SINGLES: &[&str] = &[
    "S10E01.1080p",
    "S10E02.1080p",
    "S10E04.1080p",
    "S10E03.1080p",
    "S10E05.1080p",
];

#[tokio::test]
async fn five_singles_beat_the_pack() {
    let library = Script {
        episodes: 5,
        unaired: &[],
        special: false,
        held: &[],
        shadow: false,
        steps: OPERATORS_EXAMPLE,
        taken: SINGLES,
    }
    .run()
    .await;
    assert_eq!(library.placed, 5, "five files, one per episode");
    assert!(library.fulfilled, "the Want is done");
}

#[tokio::test]
async fn in_shadow_mode_the_operators_example_would_take_the_same() {
    Script {
        episodes: 5,
        unaired: &[],
        special: false,
        held: &[],
        shadow: true,
        steps: OPERATORS_EXAMPLE,
        taken: SINGLES,
    }
    .run()
    .await;
}

#[tokio::test]
async fn a_pack_first_takes_the_season_and_no_single_after() {
    for shadow in [false, true] {
        Script {
            episodes: 5,
            unaired: &[],
            special: false,
            held: &[],
            shadow,
            steps: &[Feed("S10.1080p"), Feed("S10E01.1080p"), Feed("S10E03.720p")],
            taken: &["S10.1080p"],
        }
        .run()
        .await;
    }
}

#[tokio::test]
async fn a_pack_with_two_missing_fills_them_and_keeps_the_rest() {
    for shadow in [false, true] {
        let library = Script {
            episodes: 5,
            unaired: &[],
            special: false,
            held: &[1, 2, 3],
            shadow,
            steps: &[Feed("S10.1080p"), Feed("S10E05.1080p")],
            taken: &["S10.1080p"],
        }
        .run()
        .await;
        if !shadow {
            assert_eq!(library.placed, 5, "three kept, two from the pack");
        }
    }
}

#[tokio::test]
async fn a_search_for_two_missing_takes_the_pack() {
    let library = Script {
        episodes: 5,
        unaired: &[],
        special: false,
        held: &[1, 2, 3],
        shadow: false,
        steps: &[Search(&["S10.1080p"])],
        taken: &["S10.1080p"],
    }
    .run()
    .await;
    assert_eq!(library.placed, 5, "one Job searched the season for both");
}

#[tokio::test]
async fn a_pack_with_nothing_missing_is_not_taken_at_the_same_level() {
    Script {
        episodes: 3,
        unaired: &[],
        special: false,
        held: &[1, 2, 3],
        shadow: false,
        steps: &[Feed("S10.1080p")],
        taken: &[],
    }
    .run()
    .await;
}

#[tokio::test]
async fn three_of_five_missing_take_the_pack() {
    Script {
        episodes: 5,
        unaired: &[],
        special: false,
        held: &[],
        shadow: false,
        steps: &[
            Feed("S10E01.1080p"),
            Feed("S10E02.1080p"),
            Feed("S10.1080p"),
            Feed("S10E05.1080p"),
        ],
        taken: &["S10E01.1080p", "S10E02.1080p", "S10.1080p"],
    }
    .run()
    .await;
}

#[tokio::test]
async fn episodes_out_of_order_and_repeated_are_taken_once() {
    Script {
        episodes: 3,
        unaired: &[],
        special: false,
        held: &[],
        shadow: false,
        steps: &[
            Feed("S10E03.1080p"),
            Feed("S10E01.1080p"),
            Feed("S10E03.1080p.PROPER"),
            Feed("S10E01.1080p"),
            Feed("S10E02.1080p"),
            Feed("S10.1080p"),
        ],
        taken: &["S10E03.1080p", "S10E01.1080p", "S10E02.1080p"],
    }
    .run()
    .await;
}

#[tokio::test]
async fn of_two_packs_the_better_level_wins() {
    // In one poll: ranked together.
    Script {
        episodes: 3,
        unaired: &[],
        special: false,
        held: &[],
        shadow: false,
        steps: &[FeedTogether(&["S10.720p", "S10.1080p"])],
        taken: &["S10.1080p"],
    }
    .run()
    .await;
    // One after the other: the second is not better than the first's files.
    Script {
        episodes: 3,
        unaired: &[],
        special: false,
        held: &[],
        shadow: false,
        steps: &[Feed("S10.1080p"), Feed("S10.720p")],
        taken: &["S10.1080p"],
    }
    .run()
    .await;
    // 720p is the lower Level, so the 1080p pack upgrades all three.
    Script {
        episodes: 3,
        unaired: &[],
        special: false,
        held: &[],
        shadow: false,
        steps: &[Feed("S10.720p"), Feed("S10.1080p")],
        taken: &["S10.720p", "S10.1080p"],
    }
    .run()
    .await;
}

#[tokio::test]
async fn a_pack_of_a_lower_level_beats_singles_of_a_higher() {
    Script {
        episodes: 3,
        unaired: &[],
        special: false,
        held: &[],
        shadow: false,
        steps: &[FeedTogether(&[
            "S10E01.1080p",
            "S10.720p",
            "S10E02.1080p",
            "S10E03.1080p",
        ])],
        taken: &["S10.720p"],
    }
    .run()
    .await;
    // Through search: the whole season is one Job, which asks for the season.
    Script {
        episodes: 3,
        unaired: &[],
        special: false,
        held: &[],
        shadow: false,
        steps: &[Search(&[
            "S10E01.1080p",
            "S10.720p",
            "S10E02.1080p",
            "S10E03.1080p",
        ])],
        taken: &["S10.720p"],
    }
    .run()
    .await;
}

#[tokio::test]
async fn a_pack_for_a_season_still_airing_is_not_taken() {
    Script {
        episodes: 5,
        unaired: &[5],
        special: false,
        held: &[],
        shadow: false,
        steps: &[
            Feed("S10E01.1080p"),
            Feed("S10.1080p"),
            Feed("S10E02.1080p"),
        ],
        taken: &["S10E01.1080p", "S10E02.1080p"],
    }
    .run()
    .await;
}

#[tokio::test]
async fn a_file_of_two_episodes_is_taken_for_the_two_missing() {
    Script {
        episodes: 5,
        unaired: &[],
        special: false,
        held: &[1, 2, 3],
        shadow: false,
        steps: &[Feed("S10E04E05.1080p"), Feed("S10.1080p")],
        taken: &["S10E04E05.1080p"],
    }
    .run()
    .await;
}

#[tokio::test]
async fn a_pack_of_the_season_and_its_specials_holds_a_skipped_special() {
    Script {
        episodes: 3,
        unaired: &[],
        special: true,
        held: &[],
        shadow: false,
        steps: &[Feed("S00-S10.1080p"), Feed("S10.1080p")],
        taken: &["S10.1080p"],
    }
    .run()
    .await;
}

#[tokio::test]
async fn a_restart_in_the_middle_changes_nothing() {
    Script {
        episodes: 5,
        unaired: &[],
        special: false,
        held: &[],
        shadow: false,
        steps: &[
            Feed("S10E01.1080p"),
            Feed("S10E02.1080p"),
            Feed("S10E04.1080p"),
            Restart,
            Feed("S10E03.1080p"),
            Feed("S10.1080p"),
            Restart,
            Feed("S10E05.1080p"),
        ],
        taken: SINGLES,
    }
    .run()
    .await;
}

#[tokio::test]
async fn a_pack_while_a_single_downloads_leaves_it_and_fills_the_rest() {
    let library = Script {
        episodes: 5,
        unaired: &[],
        special: false,
        held: &[1, 2],
        shadow: false,
        steps: &[FeedRunning("S10E03.1080p"), Feed("S10.1080p"), Finish],
        taken: &["S10E03.1080p", "S10.1080p"],
    }
    .run()
    .await;
    assert_eq!(
        library.placed, 5,
        "S10E03 from its single, S10E04-05 from the pack"
    );
    // One missing besides the one on its way: the pack waits.
    Script {
        episodes: 4,
        unaired: &[],
        special: false,
        held: &[1, 2],
        shadow: false,
        steps: &[FeedRunning("S10E03.1080p"), Feed("S10.1080p"), Finish],
        taken: &["S10E03.1080p"],
    }
    .run()
    .await;
}

/// Search, where the Feed's pick differs: an episode the comb looks for alone, whose only
/// Release is the pack, says why, and a person can take the pack by name.
#[tokio::test]
async fn the_only_release_a_full_season_is_said_and_taken_by_hand() {
    let mut run = Script {
        episodes: 5,
        unaired: &[],
        special: false,
        held: &[1, 2, 3, 4],
        shadow: false,
        steps: &[Feed("S10.1080p"), Search(&["S10E01.1080p", "S10.1080p"])],
        taken: &[],
    }
    .start()
    .await;
    run.play().await;
    let missed = run.missed().await;
    assert!(
        missed.starts_with("The only Release is a full season, and one episode is missing"),
        "{missed}"
    );

    let jobs = run
        .call(
            "want_search",
            json!({"want_id": run.want_id, "release_name": name("S10.1080p")}),
        )
        .await;
    assert_eq!(jobs["jobs"].as_array().unwrap().len(), 1, "{jobs:#}");
    run.tick().await;
    run.finish().await;
    assert_eq!(run.taken(), ["S10.1080p"]);
    let library = run.library().await;
    assert!(library.fulfilled);
    assert_eq!(library.placed, 5, "four kept, the fifth from the pack");
}

fn name(short: &str) -> String {
    format!("Severance.{short}.WEB-DL-X")
}

fn release(short: &str) -> Release {
    let indexer = IndexerId::new("tracker");
    let name = name(short);
    Release {
        id: ReleaseId::of(&indexer, &name),
        indexer_id: indexer,
        name,
        link: DownloadLink::marked(
            "magnet:?xt=urn:btih:secret",
            &bowerbird_core::Access::default(),
        ),
        bytes: None,
        seeders: Some(5),
        peers: None,
        published_at: None,
        categories: vec![5000],
        ids: ExternalIds::default(),
        info_url: None,
    }
}

/// A Feed newest first, all on one page, and what searches find.
#[derive(Default)]
struct FakeFeed {
    feed: Mutex<Vec<Release>>,
    found: Mutex<Vec<Release>>,
}

impl IndexerProtocol for FakeFeed {
    fn search<'a>(
        &'a self,
        _: &'a SearchQuery,
    ) -> BoxFuture<'a, Result<Vec<Release>, OperationError>> {
        futures::future::ready(Ok(self.found.lock().unwrap().clone())).boxed()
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
            self.feed.lock().unwrap().clone()
        } else {
            Vec::new()
        };
        futures::future::ready(Ok(FeedPage::numbered(page, found))).boxed()
    }
}

struct Run {
    dir: TempDir,
    store: Store,
    bus: EventBus,
    client: Arc<FakeDownloadClient>,
    placer: Arc<FakePlacer>,
    indexer: Arc<FakeFeed>,
    engine: Engine,
    metadata: TitleMetadata,
    shadow: bool,
    want_id: WantId,
    now: i64,
    /// Downloads finished so far, `fake-1` first.
    finished: usize,
    /// Downloads before the script: the held episodes.
    before: usize,
    steps: Vec<Step>,
}

/// What the Library holds once a script ends.
struct Placed {
    placed: usize,
    fulfilled: bool,
}

impl Script {
    async fn run(self) -> Placed {
        let expected = self.taken;
        let mut run = self.start().await;
        run.play().await;
        let taken = if run.shadow {
            run.would_take().await
        } else {
            run.taken()
        };
        assert_eq!(taken, expected, "{:?}", run.steps);
        run.library().await
    }

    async fn start(self) -> Run {
        let air = |number: u32| ReleaseDates {
            air: Some(if self.unaired.contains(&number) {
                "2099-01-01".into()
            } else {
                format!("2026-01-{number:02}")
            }),
            ..ReleaseDates::default()
        };
        let mut parts: Vec<PartMetadata> = (1..=self.episodes)
            .map(|number| PartMetadata {
                absolute: None,
                running_minutes: None,
                season: Some(10),
                number: Some(number),
                name: None,
                release_dates: air(number),
            })
            .collect();
        if self.special {
            parts.insert(
                0,
                PartMetadata {
                    absolute: None,
                    running_minutes: None,
                    season: Some(0),
                    number: Some(1),
                    name: None,
                    release_dates: air(1),
                },
            );
        }
        let metadata = TitleMetadata {
            kind: Kind::Show,
            status: None,
            name: "Severance".into(),
            year: Some(2022),
            ids: ExternalIds {
                tmdb_id: Some(95_396),
                ..ExternalIds::default()
            },
            parts,
            poster: None,
            aliases: Vec::new(),
            original_name: None,
            overview: None,
            facts: Default::default(),
        };
        let dir = TempDir::new().unwrap();
        let store = Store::new(
            StoreSettings {
                path: dir.path().join("bowerbird.db"),
            },
            &[bowerbird_engine::MIGRATIONS, bowerbird_library::MIGRATIONS],
        );
        std::fs::create_dir_all(dir.path().join("shows")).unwrap();
        let bus = EventBus::default();
        let client = Arc::new(FakeDownloadClient::default());
        let placer = Arc::new(FakePlacer::default());
        let indexer = Arc::new(FakeFeed::default());
        let engine = engine(
            &dir, &store, &bus, &client, &placer, &indexer, &metadata, false,
        );
        let input = NewWant {
            kind: Kind::Show,
            name: "Severance".into(),
            year: Some(2022),
            ids: ExternalIds::default(),
            scope: Scope::default(),
            profile_id: ProfileId::new("hd"),
        };
        let added_bus = bus.clone();
        let want = store
            .call(move |c| want::add(c, &added_bus, input))
            .await
            .unwrap();
        let mut run = Run {
            dir,
            store,
            bus,
            client,
            placer,
            indexer,
            engine,
            metadata,
            shadow: self.shadow,
            want_id: want.id,
            now: bowerbird_core::date::now_seconds(),
            finished: 0,
            before: 0,
            steps: self.steps.to_vec(),
        };
        // Matched, and searched once as a new Want: nothing is out yet.
        run.engine.schedule_at(run.now).await;
        run.tick().await;
        for &number in self.held {
            run.feed(&[&format!("S10E{number:02}.1080p.HELD")]).await;
            run.finish().await;
        }
        run.before = run.client.added().len();
        if self.shadow {
            run.engine = run.restarted(true);
        }
        run
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "a test's whole world, built once per Engine"
)]
fn engine(
    dir: &TempDir,
    store: &Store,
    bus: &EventBus,
    client: &Arc<FakeDownloadClient>,
    placer: &Arc<FakePlacer>,
    indexer: &Arc<FakeFeed>,
    metadata: &TitleMetadata,
    shadow: bool,
) -> Engine {
    let protocol: Arc<dyn IndexerProtocol> = indexer.clone();
    let all = BTreeMap::from([(IndexerId::new("tracker"), protocol)]);
    // Chosen at once, so each tick here is one decision.
    let hd: Profile = serde_json::from_value(json!({
        "levels": [{ "resolution": "1080p" }, { "resolution": "720p" }],
        "except": r#"quality.source != "web_dl""#,
        "choose_after_hours": 0,
    }))
    .unwrap();
    let scripts = Arc::new(ScriptHost::new(Default::default()));
    let (_, profiles) = watch::channel(Arc::new(BTreeMap::from([(ProfileId::new("hd"), hd)])));
    let plugins = Plugins {
        metadata_source: Arc::new(FakeMetadataSource {
            titles: vec![metadata.clone()],
        }),
        indexers: Arc::new(move || all.clone()),
        profiles: Profiles::new(profiles, &scripts),
        download_client: Some(client.clone()),
        processors: Vec::new(),
        matcher: Arc::new(bowerbird_library::KindMatcher),
        container_reader: Arc::new(FakeContainerReader),
        placer: placer.clone(),
    };
    let library = Library {
        roots: BTreeMap::from([(
            RootId::new("shows"),
            Root {
                path: dir.path().join("shows"),
                storage: Storage::default(),
            },
        )]),
        default_root: RootId::new("shows"),
        placement_script: String::new(),
        naming: Default::default(),
        max_gone_percent: 10,
        scan_interval_hours: 6.0,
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
            start_spacing_seconds: 1,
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

impl Run {
    fn restarted(&self, shadow: bool) -> Engine {
        engine(
            &self.dir,
            &self.store,
            &self.bus,
            &self.client,
            &self.placer,
            &self.indexer,
            &self.metadata,
            shadow,
        )
    }

    async fn play(&mut self) {
        for step in self.steps.clone() {
            match step {
                Feed(short) => {
                    self.feed(&[short]).await;
                    self.finish().await;
                }
                FeedTogether(shorts) => {
                    self.feed(shorts).await;
                    self.finish().await;
                }
                FeedRunning(short) => self.feed(&[short]).await,
                Finish => self.finish().await,
                Search(shorts) => {
                    *self.indexer.found.lock().unwrap() =
                        shorts.iter().map(|short| release(short)).collect();
                    let want_id = self.want_id.clone();
                    self.engine.search(want_id).await.unwrap();
                    self.tick().await;
                    self.finish().await;
                }
                Restart => self.engine = self.restarted(self.shadow),
            }
        }
    }

    /// Publishes the Releases, then polls once a Feed interval later.
    async fn feed(&mut self, shorts: &[&str]) {
        {
            let mut feed = self.indexer.feed.lock().unwrap();
            for short in shorts {
                feed.insert(0, release(short));
            }
        }
        self.now += 16 * MINUTE;
        self.engine.follow(self.now).await;
        self.tick().await;
    }

    async fn tick(&self) {
        for _ in 0..3 {
            self.engine.tick().await.unwrap();
        }
    }

    /// Every Download added since the last finish completes, a file per episode it names.
    async fn finish(&mut self) {
        let added = self.client.added();
        for (index, release) in added.iter().enumerate().skip(self.finished) {
            let files = episode_files(&release.name, self.metadata.parts.len())
                .into_iter()
                .map(|file| DownloadFile {
                    path: PathBuf::from(format!("/downloads/{}/{file}", release.name)),
                    bytes: 1000,
                })
                .collect();
            let id = ClientDownloadId::new(format!("fake-{}", index + 1));
            self.client.complete(&id, files);
        }
        self.finished = added.len();
        self.tick().await;
    }

    /// The short names of every Download since the script started.
    fn taken(&self) -> Vec<String> {
        self.client.added()[self.before..]
            .iter()
            .map(|release| short(&release.name))
            .collect()
    }

    async fn would_take(&self) -> Vec<String> {
        let listed = self.call("would_take_list", json!({})).await;
        let mut names: Vec<String> = listed["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| short(item["release_name"].as_str().unwrap()))
            .collect();
        // Newest first.
        names.reverse();
        names
    }

    async fn call(&self, operation: &str, input: Value) -> Value {
        let mut registry = bowerbird_core::Registry::default();
        bowerbird_engine::register(&mut registry, &self.engine, &self.store).unwrap();
        let context = bowerbird_core::CallContext {
            caller: bowerbird_core::Caller::Local,
        };
        registry.call(context, operation, input).await.unwrap()
    }

    /// The Want's first `missed`, in the words of its `choose` step.
    async fn missed(&self) -> String {
        let id = self.want_id.clone();
        let want = self
            .store
            .call(move |c| {
                let mut wants = [want::get(c, &id)?];
                want::with_missed(c, &mut wants)?;
                let [want] = wants;
                Ok(want)
            })
            .await
            .unwrap();
        let missed = want.missed.first().unwrap();
        let job = self.call("job_get", json!({"job_id": missed.job_id})).await;
        let steps = job["steps"].as_array().unwrap();
        let choose = steps.iter().rfind(|step| step["step"] == "choose").unwrap();
        choose["reason"].as_str().unwrap().to_owned()
    }

    async fn library(&self) -> Placed {
        let id = self.want_id.clone();
        let (fulfilled, available) = self
            .store
            .call(move |c| {
                let fulfilled = matches!(
                    want::get(c, &id),
                    Err(bowerbird_store::StoreError::NotFound(_))
                );
                let available: i64 = c.query_row(
                    "SELECT count(*) FROM part WHERE state = ?1",
                    [PartState::Available.as_str()],
                    |r| r.get(0),
                )?;
                Ok((fulfilled, available))
            })
            .await
            .unwrap();
        let available = usize::try_from(available).unwrap();
        Placed {
            placed: available,
            fulfilled,
        }
    }
}

/// `S10E01.1080p` from `Severance.S10E01.1080p.WEB-DL-X`.
fn short(name: &str) -> String {
    name.trim_start_matches("Severance.")
        .trim_end_matches(".WEB-DL-X")
        .to_owned()
}

/// The videos a Release brings: one per episode it names, every episode for a pack.
fn episode_files(name: &str, episodes: usize) -> Vec<String> {
    let short = short(name);
    let code = short.split('.').next().unwrap_or_default();
    let quality = short.trim_start_matches(code).trim_start_matches('.');
    let numbers: Vec<u32> = code
        .split('E')
        .skip(1)
        .filter_map(|n| n.parse().ok())
        .collect();
    if numbers.is_empty() {
        let count = u32::try_from(episodes).unwrap();
        return (1..=count)
            .map(|n| format!("Severance.S10E{n:02}.{quality}.WEB-DL-X.mkv"))
            .collect();
    }
    vec![format!("Severance.{code}.{quality}.WEB-DL-X.mkv")]
}
