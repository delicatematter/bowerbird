//! One Want for a Title's whole life (#1057, #1432), on the paused clock: asked for, matched,
//! searched, downloaded, placed by the real Placer into a temp Media path, Done, then
//! reopened on the same id and Done again. Every word is the one `want_get` serves.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(
    clippy::disallowed_methods,
    reason = "tests write their Downloads and read the Media path"
)]

mod common;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use bowerbird_core::fake::{FakeFeed, FakeMetadataSource};
use bowerbird_core::id::TitleId;
use bowerbird_core::plugin::{
    ClientDownloadId, DownloadFigures, DownloadFile, DownloadState, MetadataSource, PartMetadata,
    ReleaseDates, ShowStatus, TitleMetadata, TitleQuery,
};
use bowerbird_core::{
    CallContext, Caller, ErrorKind, ExternalIds, Kind, OperationError, Registry, Release,
    RemoveWhen, SeedingRule, Span, WarningKind, date,
};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_library::OwnFolders;
use bowerbird_placer::FilePlacer;
use bowerbird_wants::want;
use common::World;
use futures::future::BoxFuture;
use serde_json::{Value, json};

/// A metadata source whose answer a test changes, counting its lookups.
#[derive(Default)]
struct Source {
    answer: Mutex<Arc<FakeMetadataSource>>,
    lookups: AtomicU32,
}

impl Source {
    fn lists(&self, title: TitleMetadata) {
        *self.answer.lock().unwrap() = Arc::new(FakeMetadataSource {
            titles: vec![title],
        });
    }

    fn now(&self) -> Arc<FakeMetadataSource> {
        Arc::clone(&self.answer.lock().unwrap())
    }

    fn lookups(&self) -> u32 {
        self.lookups.load(Ordering::Relaxed)
    }
}

impl MetadataSource for Source {
    fn search<'a>(
        &'a self,
        query: &'a TitleQuery,
    ) -> BoxFuture<'a, Result<Vec<TitleMetadata>, OperationError>> {
        let now = self.now();
        Box::pin(async move { now.search(query).await })
    }

    fn lookup<'a>(
        &'a self,
        kind: Kind,
        ids: &'a ExternalIds,
    ) -> BoxFuture<'a, Result<TitleMetadata, OperationError>> {
        self.lookups.fetch_add(1, Ordering::Relaxed);
        let now = self.now();
        Box::pin(async move { now.lookup(kind, ids).await })
    }

    fn requests_sent(&self) -> u64 {
        0
    }
}

/// `hd` (1080p, then 720p) and `uhd` (2160p, then 1080p), both choosing at once.
fn profiles() -> bowerbird_rules::Profiles {
    common::profiles(json!({
        "hd": {"levels": [{"resolution": "1080p"}, {"resolution": "720p"}], "choose_after": "0s"},
        "uhd": {"levels": [{"resolution": "2160p"}, {"resolution": "1080p"}], "choose_after": "0s"},
    }))
}

fn release(name: &str) -> Release {
    Release {
        bytes: None,
        ..common::release_from("tracker", name)
    }
}

/// A Title asked for through `want_add`, with the stand-in Tracker and download client and
/// the real Placer over a temp `media` folder.
struct Life {
    world: World,
    feed: Arc<FakeFeed>,
    source: Arc<Source>,
    engine: Engine,
    registry: Registry,
    want_id: Value,
    /// The worker's clock, Unix seconds.
    now: i64,
    /// Downloads completed so far, by client id.
    completed: BTreeSet<String>,
    /// `warning_raised` Events when the client last went down.
    raised: i64,
}

impl Life {
    async fn new(asked: Value) -> Self {
        Self::seeding(asked, SeedingRule::UNMANAGED).await
    }

    /// [`Life::new`] with `rule` for every Tracker's Downloads.
    async fn seeding(asked: Value, rule: SeedingRule) -> Self {
        let mut world = World::with_media_paths(|dir| vec![("media", dir.join("media"))]);
        let own_folders = OwnFolders::state(world.dir.path())
            .with("engine.workspace_dir", world.path("workspaces"));
        world.library_config = world.library_config.clone().with_own_folders(own_folders);
        let feed = FakeFeed::new(true);
        let source = Arc::new(Source::default());
        let plugins = Plugins {
            metadata_source: source.clone(),
            indexers: common::indexers(vec![("tracker", feed.clone())]),
            profiles: profiles(),
            placer: Arc::new(FilePlacer),
            seeding_rules: common::fixed(rule),
            ..world.plugins()
        };
        let engine = world.engine(world.settings(), plugins);
        let registry = world.registry_with(&profiles(), &engine);
        let added = call(&registry, "want_add", asked).await;
        assert_eq!(added["existed"], false, "{added}");
        Self {
            want_id: added["id"].clone(),
            world,
            feed,
            source,
            engine,
            registry,
            now: common::now(),
            completed: BTreeSet::new(),
            raised: 0,
        }
    }

    async fn call(&self, name: &str, input: Value) -> Value {
        call(&self.registry, name, input).await
    }

    /// The Want's word as `want_get` serves it. `want_list` serves the same, and lists it
    /// unasked while it is open (`want::is_open`, #2469).
    async fn word(&self) -> String {
        let got = self
            .call("want_get", json!({"want_id": self.want_id}))
            .await;
        assert_eq!(got["want"]["id"], self.want_id, "the same Want");
        let word = got["want"]["state"].as_str().unwrap().to_owned();
        let listed = |input: Value| {
            let word = word.clone();
            async move {
                let listed = self.call("want_list", input).await;
                let mut items = listed["items"].as_array().unwrap().iter();
                items.any(|item| item["id"] == self.want_id && item["state"] == word.as_str())
            }
        };
        assert!(listed(json!({"states": [word]})).await, "{word}");
        let title_id: TitleId = serde_json::from_value(got["want"]["title"]["id"].clone()).unwrap();
        let store = &self.world.store;
        let open = store.call(move |c| want::is_open(c, &title_id)).await;
        assert_eq!(listed(json!({})).await, open.unwrap(), "{word}");
        word
    }

    /// The worker a minute on: matches, refreshes and searches what is due, then moves the
    /// Jobs.
    async fn run(&mut self) {
        self.now += 60;
        self.engine.pace_at(self.now).await;
        self.tick().await;
    }

    async fn tick(&self) {
        for _ in 0..3 {
            self.engine.tick_at(self.now).await.unwrap();
        }
    }

    /// `names` show up in the Feed, read one Feed interval later.
    async fn feed(&mut self, names: &[&str]) {
        self.feed.publish(names.iter().map(|name| release(name)));
        self.now += 16 * 60;
        self.engine.follow(self.now).await;
        self.tick().await;
    }

    /// The source lists `title` now, and a `title_refresh` run reads it if due.
    async fn refresh(&mut self, title: TitleMetadata) {
        self.source.lists(title);
        self.engine
            .refresh_titles_since(self.now, false)
            .await
            .unwrap();
        self.run().await;
    }

    /// Each added Download not completed yet starts downloading.
    async fn downloading(&self) {
        self.client_reads(DownloadState::Downloading).await;
    }

    /// Every open Download half done and in `state`.
    async fn client_reads(&self, state: DownloadState) {
        for (id, _) in self.open_downloads() {
            let figures = DownloadFigures::default();
            (self.world.client).set_status(&id, state, 0.5, figures);
        }
        self.tick().await;
    }

    /// Every Download added and not completed, with its Release's name.
    fn open_downloads(&self) -> Vec<(ClientDownloadId, String)> {
        let added = self.world.client.added();
        let removed = self.world.client.removed();
        added
            .iter()
            .enumerate()
            .map(|(n, release)| (ClientDownloadId::new(format!("fake-{}", n + 1)), release))
            .filter(|(id, _)| !self.completed.contains(id.as_str()) && !removed.contains(id))
            .map(|(id, release)| (id, release.name.clone()))
            .collect()
    }

    /// Each open Download completes with one video named as its Release, written first
    /// under `downloads/`.
    async fn complete(&mut self) {
        for (id, name) in self.open_downloads() {
            let path = self.world.path(format!("downloads/{name}/{name}.mkv"));
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, name.as_bytes()).unwrap();
            let bytes = name.len() as u64;
            (self.world.client).complete(&id, vec![DownloadFile { path, bytes }]);
            self.completed.insert(id.as_str().to_owned());
        }
        self.tick().await;
    }

    /// Every file in the Media path, relative and sorted.
    fn media(&self) -> Vec<String> {
        tree(&self.world.path("media"))
    }

    /// The Want's Events, oldest first: each name, with its `change` where it has one. Each
    /// names this Want.
    async fn want_events(&self) -> Vec<String> {
        let logged: Vec<(String, Option<String>, Option<String>)> = self
            .world
            .store
            .call(|c| {
                let mut statement = c.prepare(
                    "SELECT name, json_extract(payload, '$.want.id'),
                         json_extract(payload, '$.change')
                     FROM event WHERE name LIKE 'want_%' ORDER BY seq",
                )?;
                let rows =
                    statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
                Ok(rows.collect::<Result<Vec<_>, _>>()?)
            })
            .await
            .unwrap();
        let id = self.want_id.as_str().unwrap();
        logged
            .into_iter()
            .map(|(name, want, change)| {
                assert_eq!(want.as_deref(), Some(id), "{name} names another Want");
                match change {
                    Some(change) => format!("{name}: {change}"),
                    None => name,
                }
            })
            .collect()
    }

    /// How many Events of `name` were logged.
    async fn count(&self, name: &'static str) -> i64 {
        self.world
            .store
            .call(move |c| {
                Ok(c.query_row(
                    "SELECT count(*) FROM event WHERE name = ?1",
                    [name],
                    |row| row.get(0),
                )?)
            })
            .await
            .unwrap()
    }

    /// The Releases handed to the client, in order.
    fn added(&self) -> Vec<String> {
        let added = self.world.client.added();
        added.into_iter().map(|release| release.name).collect()
    }
}

async fn call(registry: &Registry, name: &str, input: Value) -> Value {
    let caller = Caller::User(bowerbird_core::id::UserId::generate());
    let context = CallContext { caller };
    match registry.call(context, name, input).await {
        Ok(output) => output,
        Err(error) => panic!("{name}: {error:?}"),
    }
}

/// Every file under `dir`, relative and sorted.
fn tree(dir: &Path) -> Vec<String> {
    fn walk(root: &Path, dir: &Path, into: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries {
            let path: PathBuf = entry.unwrap().path();
            if path.is_dir() {
                walk(root, &path, into);
            } else {
                into.push(path.strip_prefix(root).unwrap().display().to_string());
            }
        }
    }
    let mut files = Vec::new();
    walk(dir, dir, &mut files);
    files.sort();
    files
}

const SHOW: &str = "Lantern Bay";

/// Lantern Bay with `episodes` `(season, number)`, all aired.
fn lantern_bay(status: ShowStatus, episodes: &[(u32, u32)]) -> TitleMetadata {
    let episode = |&(season, number): &(u32, u32)| PartMetadata {
        season: Some(season),
        number: Some(number),
        running_minutes: Some(45),
        release_dates: ReleaseDates {
            air: Some(format!("2024-0{season}-0{number}")),
            ..ReleaseDates::default()
        },
        ..PartMetadata::default()
    };
    TitleMetadata {
        kind: Kind::Show,
        status: Some(status),
        name: SHOW.into(),
        year: Some(2022),
        ids: ExternalIds {
            tmdb_id: Some(900_101),
            tvdb_id: Some(900_102),
            ..ExternalIds::default()
        },
        parts: episodes.iter().map(episode).collect(),
        poster: None,
        aliases: Vec::new(),
        original_name: None,
        overview: None,
        facts: Default::default(),
        orders: Vec::new(),
        language_names: Vec::new(),
    }
}

fn seasons(seasons: &[u32]) -> Value {
    json!({"selection": {"seasons": seasons, "parts": []}, "future": false})
}

/// `Lantern Bay (2022)/Season 01/Lantern Bay - S01E01 [WEBDL-1080p].mkv`.
fn episode(code: &str, quality: &str) -> String {
    let season = &code[1..3];
    format!("{SHOW} (2022)/Season {season}/{SHOW} - {code} [WEBDL-{quality}].mkv")
}

fn web(code: &str, quality: &str) -> String {
    format!("Lantern.Bay.{code}.{quality}.WEB-DL-GRP")
}

/// #1057's Done when: a show's one Want from Not matched to Done, reopened by a season
/// click, by new episodes and by a new Profile, Done again each time, on the same id.
#[tokio::test(start_paused = true)]
async fn a_shows_one_want_lives_from_not_matched_to_done_and_back_on_one_id() {
    let mut life = Life::new(json!({
        "kind": "show", "name": SHOW, "year": 2022, "scope": seasons(&[1]), "profile_id": "hd",
    }))
    .await;
    assert_eq!(life.word().await, "not_matched");

    // Season 1 is out and season 2 has begun; the first search finds nothing.
    let listed = [(1, 1), (1, 2), (2, 1)];
    life.source
        .lists(lantern_bay(ShowStatus::Continuing, &listed));
    life.run().await;
    assert_eq!(life.word().await, "missing", "matched, searched, none fit");
    assert_eq!(life.feed.searches(), 1, "season 1 at once");

    let s01 = [web("S01E01", "1080p"), web("S01E02", "1080p")];
    life.feed(&[&s01[0], &s01[1]]).await;
    let mut taken = life.added();
    taken.sort();
    assert_eq!(taken, s01, "a Feed finds them");
    assert_eq!(life.word().await, "queued");
    life.downloading().await;
    assert_eq!(life.word().await, "downloading");
    life.complete().await;
    assert_eq!(
        life.media(),
        [episode("S01E01", "1080p"), episode("S01E02", "1080p")]
    );
    assert_eq!(life.word().await, "available", "season 2 is listed");
    assert_eq!(life.count("want_fulfilled").await, 1);

    // A click on season 2 on the show's page: no Profile, the same Want.
    life.feed.find(vec![release(&web("S02E01", "1080p"))]);
    let click = json!({"kind": "show", "name": SHOW, "year": 2022, "scope": seasons(&[2])});
    let clicked = life.call("want_add", click).await;
    assert_eq!(clicked["id"], life.want_id);
    assert_eq!(clicked["existed"], true);
    assert_eq!(clicked["scope"], seasons(&[1, 2]));
    assert_eq!(life.word().await, "searching", "reopened, searched at once");
    life.run().await;
    life.complete().await;
    assert_eq!(life.media().len(), 3, "{:?}", life.media());
    assert_eq!(life.word().await, "may_return", "season 2 may still grow");

    // New episodes: season 2 grows, then the show ends.
    let grown = [(1, 1), (1, 2), (2, 1), (2, 2)];
    life.now += 7 * 86_400;
    life.refresh(lantern_bay(ShowStatus::Continuing, &grown))
        .await;
    assert_eq!(life.word().await, "missing", "S02E02 joins");
    life.feed(&[&web("S02E02", "1080p")]).await;
    life.complete().await;
    assert_eq!(life.word().await, "may_return");
    life.now += 7 * 86_400;
    life.refresh(lantern_bay(ShowStatus::Ended, &grown)).await;
    assert_eq!(life.word().await, "available", "ended");
    assert_eq!(life.count("want_fulfilled").await, 2);

    // A new Profile keeps it Done; a Feed may still move a file up a Level (#1057).
    let uhd = json!({"kind": "show", "name": SHOW, "year": 2022, "profile_id": "uhd"});
    let changed = life.call("want_add", uhd).await;
    assert_eq!(changed["id"], life.want_id);
    assert_eq!(changed["title"]["profile_id"], "uhd");
    life.feed(&[&web("S01E01", "2160p")]).await;
    assert_eq!(life.word().await, "queued", "the working word");
    life.downloading().await;
    assert_eq!(life.word().await, "downloading");
    life.complete().await;
    assert_eq!(
        life.media(),
        [
            episode("S01E01", "2160p"),
            episode("S01E02", "1080p"),
            episode("S02E01", "1080p"),
            episode("S02E02", "1080p"),
        ],
        "the 1080p file goes once the 2160p one is in"
    );
    assert_eq!(life.word().await, "available");

    // Nothing recorded twice, and the history is of one Want.
    let added = life.added();
    let once: BTreeSet<&String> = added.iter().collect();
    assert_eq!(
        once.len(),
        added.len(),
        "each Release added once: {added:?}"
    );
    assert_eq!(life.count("release_placed").await, 5);
    assert_eq!(
        life.want_events().await,
        [
            "want_added",
            "want_matched",
            "want_fulfilled",
            "want_rescoped",
            "want_changed: reopened",
            "want_fulfilled",
            "want_changed: profile hd → uhd · searching 4 for better",
        ],
    );
}

const HERON: &str = "Heron Point";

fn heron() -> TitleMetadata {
    TitleMetadata {
        kind: Kind::Film,
        status: None,
        name: HERON.into(),
        year: Some(2019),
        ids: ExternalIds {
            tmdb_id: Some(900_201),
            ..ExternalIds::default()
        },
        parts: vec![PartMetadata {
            running_minutes: Some(110),
            release_dates: ReleaseDates {
                digital: Some("2019-06-01".into()),
                ..ReleaseDates::default()
            },
            ..PartMetadata::default()
        }],
        poster: None,
        aliases: Vec::new(),
        original_name: None,
        overview: None,
        facts: Default::default(),
        orders: Vec::new(),
        language_names: Vec::new(),
    }
}

/// `Heron Point (2019)/Heron Point (2019) [WEBDL-1080p].mkv`.
fn film(quality: &str) -> String {
    format!("{HERON} (2019)/{HERON} (2019) [WEBDL-{quality}].mkv")
}

fn heron_at(quality: &str) -> String {
    format!("Heron.Point.2019.{quality}.WEB-DL-GRP")
}

/// A film's one Want from Not matched to Done; asked again, given a new Profile, canceled
/// and asked again, on the same id.
#[tokio::test(start_paused = true)]
async fn a_films_one_want_lives_from_not_matched_to_done_and_back_on_one_id() {
    let asked = json!({"kind": "film", "name": HERON, "year": 2019});
    let mut life =
        Life::new(json!({"profile_id": "hd", "kind": "film", "name": HERON, "year": 2019})).await;
    assert_eq!(life.word().await, "not_matched");

    life.source.lists(heron());
    life.run().await;
    assert_eq!(life.word().await, "missing");

    life.feed(&[&heron_at("1080p")]).await;
    assert_eq!(life.word().await, "queued");
    life.downloading().await;
    assert_eq!(life.word().await, "downloading");
    life.complete().await;
    assert_eq!(life.media(), [film("1080p")]);
    assert_eq!(life.word().await, "available");

    let again = life.call("want_add", asked.clone()).await;
    assert_eq!(again["id"], life.want_id);
    assert_eq!(again["change"], Value::Null, "nothing to change");

    let mut uhd = asked.clone();
    uhd["profile_id"] = json!("uhd");
    life.call("want_add", uhd).await;
    life.feed(&[&heron_at("2160p")]).await;
    assert_eq!(life.word().await, "queued", "the working word");
    life.downloading().await;
    assert_eq!(life.word().await, "downloading");
    life.complete().await;
    assert_eq!(life.media(), [film("2160p")]);
    assert_eq!(life.word().await, "available");

    life.call("want_cancel", json!({"want_id": life.want_id}))
        .await;
    assert_eq!(life.word().await, "canceled");
    let back = life.call("want_add", asked).await;
    assert_eq!(back["id"], life.want_id);
    assert_eq!(life.word().await, "available", "its file is still held");
    assert_eq!(life.media(), [film("2160p")], "canceling kept the file");

    assert_eq!(life.count("release_placed").await, 2);
    assert_eq!(
        life.want_events().await,
        [
            "want_added",
            "want_matched",
            "want_fulfilled",
            "want_changed: profile hd → uhd · searching 1 for better",
            "want_canceled",
            "want_rescoped",
            "want_fulfilled",
        ],
    );
}

/// #2048: a done Want's running upgrade reads its Download's own word, as a Part's does,
/// and the Want stays done. Mutation: `running_upgrades` reading every sent upgrade as
/// downloading: the queued one reads Downloading.
#[tokio::test(start_paused = true)]
async fn a_done_wants_upgrade_reads_its_downloads_own_word() {
    let mut life =
        Life::new(json!({"profile_id": "hd", "kind": "film", "name": HERON, "year": 2019})).await;
    life.source.lists(heron());
    life.run().await;
    life.feed(&[&heron_at("1080p")]).await;
    life.complete().await;
    assert_eq!(life.word().await, "available");

    let uhd = json!({"kind": "film", "name": HERON, "year": 2019, "profile_id": "uhd"});
    life.call("want_add", uhd).await;
    life.feed(&[&heron_at("2160p")]).await;
    assert_eq!(life.word().await, "queued");
    for (state, word) in [
        (DownloadState::Paused, "paused"),
        (DownloadState::Error, "error"),
        (DownloadState::Downloading, "downloading"),
    ] {
        life.client_reads(state).await;
        assert_eq!(life.word().await, word);
        assert_eq!(life.count("want_fulfilled").await, 1, "{word}: still done");
    }
    life.complete().await;
    assert_eq!(life.media(), [film("2160p")]);
    assert_eq!(life.word().await, "available");
}

/// A film with only a cinema date, as Radarr's service gives one with only a premiere (#1782).
fn cinema_only(name: &str, cinema: &str) -> TitleMetadata {
    TitleMetadata {
        name: name.into(),
        parts: vec![PartMetadata {
            release_dates: ReleaseDates {
                cinema: Some(cinema.into()),
                ..ReleaseDates::default()
            },
            ..PartMetadata::default()
        }],
        ..heron()
    }
}

/// BEHAVIORS.md 6.9: a film with only a premiere is searched once that day has come, and
/// reads Missing until found. One premiering next year reads Unreleased.
#[tokio::test(start_paused = true)]
async fn a_film_with_only_a_premiere_is_searched_once_out() {
    let next_year = date::year(&date::today()).unwrap() + 1;
    for (cinema, word, searched) in [
        ("2007-11-19".to_owned(), "missing", true),
        (format!("{next_year}-06-22"), "unreleased", false),
    ] {
        let asked = json!({"profile_id": "hd", "kind": "film", "name": "Saltmere"});
        let mut life = Life::new(asked).await;
        life.source.lists(cinema_only("Saltmere", &cinema));
        life.run().await;
        assert_eq!(life.word().await, word, "{cinema}");
        assert_eq!(life.feed.searches() > 0, searched, "{cinema}");
    }
}

/// BEHAVIORS.md 6.1, 3.2 (#2516): a film in cinemas since yesterday, with only a cam on the
/// Tracker, is searched once as it comes out, then only after the backlog search's minimum
/// interval, a day by default.
/// Mutation: the backlog rest set to an hour: the second search comes within the day.
#[tokio::test(start_paused = true)]
async fn a_film_out_since_yesterday_with_nothing_acceptable_is_searched_once_a_day() {
    let yesterday = date::date(date::days(&date::today()).unwrap() - 1);
    let asked = json!({"profile_id": "hd", "kind": "film", "name": "Saltmere"});
    let mut life = Life::new(asked).await;
    life.feed
        .find(vec![release("Saltmere.2019.1080p.HDCAM-GRP")]);
    life.source.lists(cinema_only("Saltmere", &yesterday));
    life.run().await;
    assert_eq!(life.word().await, "missing");
    assert_eq!(life.feed.searches(), 1, "searched as it comes out");
    assert!(life.added().is_empty(), "the cam is refused");

    for _ in 0..23 {
        life.now += 3600;
        life.run().await;
    }
    assert_eq!(life.feed.searches(), 1, "rests within the day");
    life.now += 3600;
    life.run().await;
    assert_eq!(life.feed.searches(), 2, "the backlog search a day on");
}

/// BEHAVIORS.md 6.1 (#2360): a film with no date at all and a past year is out and searched.
/// Mutation: the year ignored (the bug): it reads unreleased.
#[tokio::test(start_paused = true)]
async fn a_film_with_no_dates_and_a_past_year_reads_out_and_is_searched() {
    let asked = json!({"profile_id": "hd", "kind": "film", "name": "Saltmere"});
    let mut life = Life::new(asked).await;
    life.source.lists(TitleMetadata {
        name: "Saltmere".into(),
        year: Some(2004),
        parts: vec![PartMetadata::default()],
        ..heron()
    });
    life.run().await;
    assert_eq!(life.word().await, "missing");
    assert!(life.feed.searches() > 0, "searched");
}

/// A film of `name` with no date and no year: not out yet (6.1).
fn undated(name: &str) -> TitleMetadata {
    TitleMetadata {
        name: name.into(),
        year: None,
        parts: vec![PartMetadata::default()],
        ..heron()
    }
}

/// BEHAVIORS.md 6.11 (#2500): a film not out yet is looked up a day after its last lookup,
/// the match included, and not before.
#[tokio::test(start_paused = true)]
async fn a_film_not_out_yet_is_looked_up_after_a_day_and_not_before() {
    let asked = json!({"profile_id": "hd", "kind": "film", "name": "Saltmere"});
    let mut life = Life::new(asked).await;
    life.source.lists(undated("Saltmere"));
    life.run().await;
    assert_eq!(life.word().await, "unreleased");
    let matched = life.source.lookups();

    life.now += common::DAY / 2;
    life.refresh(undated("Saltmere")).await;
    assert_eq!(life.source.lookups(), matched, "half a day after the match");

    life.now += common::DAY / 2;
    life.refresh(undated("Saltmere")).await;
    assert_eq!(life.source.lookups(), matched + 1, "a day after the match");

    life.now += common::DAY / 2;
    life.refresh(undated("Saltmere")).await;
    assert_eq!(life.source.lookups(), matched + 1, "half a day after that");

    life.now += common::DAY / 2;
    life.refresh(undated("Saltmere")).await;
    assert_eq!(life.source.lookups(), matched + 2, "a day after that");
    assert_eq!(life.word().await, "unreleased");
    assert_eq!(life.feed.searches(), 0);
}

/// BEHAVIORS.md 6.11 (#2500): a digital date in the past, learned at a daily lookup, makes
/// a film not out yet Missing, and it is searched.
#[tokio::test(start_paused = true)]
async fn a_past_digital_date_learned_daily_makes_a_film_not_out_yet_searched() {
    let asked = json!({"profile_id": "hd", "kind": "film", "name": "Saltmere"});
    let mut life = Life::new(asked).await;
    life.source.lists(undated("Saltmere"));
    life.run().await;
    assert_eq!(life.word().await, "unreleased");

    life.now += common::DAY;
    let yesterday = date::date(life.now.div_euclid(common::DAY) - 1);
    let dated = TitleMetadata {
        parts: vec![PartMetadata {
            release_dates: ReleaseDates {
                digital: Some(yesterday),
                ..ReleaseDates::default()
            },
            ..PartMetadata::default()
        }],
        ..undated("Saltmere")
    };
    life.refresh(dated).await;
    assert_eq!(life.word().await, "missing");
    life.run().await;
    assert!(life.feed.searches() > 0, "searched once out");
}

/// BEHAVIORS.md 6.11 (#2500): a film that is out is not looked up daily or weekly.
#[tokio::test(start_paused = true)]
async fn a_film_that_is_out_is_not_looked_up_daily_or_weekly() {
    let asked = json!({"profile_id": "hd", "kind": "film", "name": "Saltmere"});
    let mut life = Life::new(asked).await;
    let out = cinema_only("Saltmere", "2007-11-19");
    life.source.lists(out.clone());
    life.run().await;
    assert_eq!(life.word().await, "missing");
    let matched = life.source.lookups();

    life.now += common::DAY;
    life.refresh(out.clone()).await;
    assert_eq!(life.source.lookups(), matched, "a day on");
    life.now += common::WEEK;
    life.refresh(out).await;
    assert_eq!(life.source.lookups(), matched, "a week on");
}

fn down() -> OperationError {
    OperationError::new(ErrorKind::Unavailable, "connection refused")
}

/// BEHAVIORS.md 7.4 at each call to the download client: an add, a poll, the files of a
/// complete Download, a removal. While it is down, a Want waiting on it reads Client down,
/// one Warning shows, and nothing is refused, lost or removed. Once it answers, each goes
/// on where it stopped.
#[tokio::test(start_paused = true)]
async fn a_client_down_at_each_call_is_waited_out_and_loses_nothing() {
    let an_hour = SeedingRule {
        managed: true,
        ratio: None,
        seed_time: Some(Span::from_seconds(3600)),
        remove_when: RemoveWhen::Any,
    };
    let asked = json!({"kind": "film", "name": HERON, "year": 2019, "profile_id": "hd"});
    let mut life = Life::seeding(asked, an_hour).await;
    life.source.lists(heron());
    life.run().await;
    assert_eq!(life.word().await, "missing");

    // The add.
    life.go_down().await;
    life.feed(&[&heron_at("1080p")]).await;
    life.outage(&[]).await;
    life.world.client.set_down(None);
    life.run().await;
    assert_eq!(life.added(), [heron_at("1080p")], "added once it answers");
    assert_eq!(life.word().await, "queued");

    // A poll.
    life.downloading().await;
    life.go_down().await;
    life.outage(&[]).await;
    life.world.client.set_down(None);
    life.run().await;
    assert_eq!(life.word().await, "downloading");

    // The files of the complete Download.
    life.go_down().await;
    life.complete().await;
    life.outage(&[]).await;
    life.world.client.set_down(None);
    life.run().await;
    assert_eq!(life.media(), [film("1080p")]);
    assert_eq!(life.word().await, "available");

    // The removal once it has seeded an hour.
    life.now += 3600;
    life.go_down().await;
    life.outage(&[film("1080p")]).await;
    life.world.client.set_down(None);
    life.run().await;
    let fake_1 = ClientDownloadId::new("fake-1");
    assert_eq!(life.world.client.removed(), [fake_1], "removed once");
    assert_eq!(life.media(), [film("1080p")]);

    assert!(life.open_warnings().await.is_empty(), "closed");
    assert_eq!(life.count("warning_raised").await, 4, "one per outage");
    assert_eq!(life.count("release_refused").await, 0);
    assert_eq!(life.added(), [heron_at("1080p")]);
}

impl Life {
    /// The client stops answering.
    async fn go_down(&mut self) {
        self.raised = self.count("warning_raised").await;
        self.world.client.set_down(Some(down()));
    }

    /// Three minutes of the client down: one open Warning, nothing removed, and `media`
    /// still the Media path. With nothing placed yet the Want waits on the client.
    async fn outage(&mut self, media: &[String]) {
        let word = if media.is_empty() {
            "client_down"
        } else {
            "available"
        };
        for _ in 0..3 {
            self.run().await;
            assert_eq!(self.word().await, word, "while down");
            let open = self.open_warnings().await;
            assert_eq!(open.len(), 1, "{open:?}");
            let reason = open[0].reason.as_deref();
            assert_eq!(reason, Some("connection refused"), "{open:?}");
        }
        let raised = self.count("warning_raised").await;
        assert_eq!(raised, self.raised + 1, "warned once");
        assert_eq!(self.world.client.removed(), [], "nothing removed");
        assert_eq!(self.media(), media, "nothing placed or lost");
    }

    async fn open_warnings(&self) -> Vec<bowerbird_core::Warning> {
        self.world
            .open_warnings(WarningKind::ClientUnavailable)
            .await
    }
}
