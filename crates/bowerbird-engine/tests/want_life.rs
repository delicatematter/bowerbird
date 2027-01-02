//! One Want for a Title's whole life, on the paused clock: asked for, matched,
//! searched, downloaded, placed by the real Placer into a temp Media path, Done, then
//! reopened on the same id and Done again. Every word is the one `title_read` serves.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(
    clippy::disallowed_methods,
    reason = "tests write their downloads and read the media path"
)]

use crate::common;

use std::collections::BTreeSet;
use std::ops::Deref;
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
    ErrorKind, ExternalIds, Kind, OperationError, RemoveWhen, SeedingRule, Span, WarningKind, date,
};
use bowerbird_library::OwnFolders;
use bowerbird_library::placer::FilePlacer;
use bowerbird_titles::want;
use common::{DAY, Rig, World, levels, unsized_release};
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
        self.lists_all(vec![title]);
    }

    fn lists_all(&self, titles: Vec<TitleMetadata>) {
        *self.answer.lock().unwrap() = Arc::new(FakeMetadataSource { titles });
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

/// A Title asked for through `title_create`, with the stand-in Tracker and download client and
/// the real Placer over a temp `media` folder.
struct Life {
    rig: Rig,
    feed: Arc<FakeFeed>,
    source: Arc<Source>,
    want_id: Value,
    title_id: Value,
    /// The worker's clock, Unix seconds.
    now: i64,
    /// Downloads completed so far, by client id.
    completed: BTreeSet<String>,
    /// `warning.raised` Events when the client last went down.
    raised: i64,
}

impl Deref for Life {
    type Target = Rig;

    fn deref(&self) -> &Rig {
        &self.rig
    }
}

impl Life {
    async fn new(asked: Value) -> Self {
        Self::seeding(asked, SeedingRule::UNMANAGED).await
    }

    /// [`Life::new`] with `rule` for every Tracker's Downloads.
    async fn seeding(asked: Value, rule: SeedingRule) -> Self {
        let mut world = World::with_media_paths(|dir| vec![("media", dir.join("media"))]);
        let own_folders = OwnFolders::config(world.dir.path())
            .with("engine.workspace_dir", world.path("workspaces"));
        world.live_library = world.live_library.clone().with_own_folders(own_folders);
        let feed = FakeFeed::new(true);
        let source = Arc::new(Source::default());
        // Both choose at once.
        let profiles = json!({
            "hd": levels(&["1080p", "720p"]),
            "uhd": levels(&["2160p", "1080p"]),
        });
        let rig = Rig::with(world, profiles, |plugins| {
            plugins.metadata_source = source.clone();
            plugins.indexers = common::indexers(vec![("tracker", feed.clone())]);
            plugins.placer = Arc::new(FilePlacer);
            plugins.seeding_rules = common::fixed(rule);
        });
        let added = rig.call("title_create", asked).await;
        assert_eq!(added["existed"], false, "{added}");
        Self {
            want_id: added["id"].clone(),
            title_id: added["title"]["id"].clone(),
            rig,
            feed,
            source,
            now: common::now(),
            completed: BTreeSet::new(),
            raised: 0,
        }
    }

    /// The film `name`, asked for under `hd`.
    async fn film(name: &str) -> Self {
        Self::new(json!({"profile_id": "hd", "kind": "film", "name": name})).await
    }

    /// The Want's word as `title_read` serves it. `title_list_wanted` serves the same, and lists it
    /// unasked while it is open (`want::is_open`).
    async fn word(&self) -> String {
        let got = self
            .call("title_read", json!({"want_id": self.want_id}))
            .await;
        assert_eq!(got["want"]["id"], self.want_id, "the same want");
        let word = got["want"]["state"].as_str().unwrap().to_owned();
        let listed = |input: Value| {
            let word = word.clone();
            async move {
                let listed = self.call("title_list_wanted", input).await;
                let mut items = listed["items"].as_array().unwrap().iter();
                items.any(|item| item["id"] == self.want_id && item["state"] == word.as_str())
            }
        };
        assert!(listed(json!({"states": [word]})).await, "{word}");
        let title_id: TitleId = serde_json::from_value(got["want"]["title"]["id"].clone()).unwrap();
        let open = (self.store).call(move |c| want::is_open(c, &title_id));
        assert_eq!(listed(json!({})).await, open.await.unwrap(), "{word}");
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
        self.feed
            .publish(names.iter().map(|name| unsized_release(name)));
        self.now += 16 * 60;
        self.engine.follow(self.now).await;
        self.tick().await;
    }

    /// The source lists `title` now, and a `title_refresh` run reads it if due.
    async fn refresh(&mut self, title: TitleMetadata) {
        self.source.lists(title);
        self.engine.refresh_titles_since(self.now).await.unwrap();
        self.engine.work_background_at(self.now).await.unwrap();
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
            (self.client).set_status(&id, state, 0.5, figures);
        }
        self.tick().await;
    }

    /// Every Download added and not completed, with its Release's name.
    fn open_downloads(&self) -> Vec<(ClientDownloadId, String)> {
        let added = self.client.added();
        let removed = self.client.removed();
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
            let path = self.path(format!("downloads/{name}/{name}.mkv"));
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, name.as_bytes()).unwrap();
            let bytes = name.len() as u64;
            (self.client).complete(&id, vec![DownloadFile { path, bytes }]);
            self.completed.insert(id.as_str().to_owned());
        }
        self.tick().await;
    }

    /// Every file in the Media path, relative and sorted.
    fn media(&self) -> Vec<String> {
        tree(&self.path("media"))
    }

    /// The Want's Events, oldest first: each name, with its `change` where it has one. Each
    /// names this Want or its Title.
    async fn want_events(&self) -> Vec<String> {
        let logged: Vec<(String, Option<String>, Option<String>)> = self
            .store
            .call(|c| {
                let mut statement = c.prepare(
                    "SELECT name, coalesce(json_extract(payload, '$.want.id'), (SELECT want.id FROM want
                         WHERE want.title_id = json_extract(payload, '$.title.id'))),
                         json_extract(payload, '$.change')
                     FROM event WHERE name IN ('title.requested', 'title.identified',
                         'title.completed', 'title.scope_updated', 'title.reopened',
                         'title.profile_updated', 'title.request_canceled') ORDER BY seq",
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
                assert_eq!(want.as_deref(), Some(id), "{name} names another want");
                match change {
                    Some(change) => format!("{name}: {change}"),
                    None => name,
                }
            })
            .collect()
    }

    /// How many Events of `name` were logged.
    async fn logged(&self, name: &'static str) -> i64 {
        self.store
            .call(move |c| {
                let sql = "SELECT count(*) FROM event WHERE name = ?1";
                Ok(c.query_row(sql, [name], |row| row.get(0))?)
            })
            .await
            .unwrap()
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
        status: Some(status),
        ids: ExternalIds {
            tmdb_id: Some(900_101),
            tvdb_id: Some(900_102),
            ..ExternalIds::default()
        },
        parts: episodes.iter().map(episode).collect(),
        ..TitleMetadata::new(Kind::Show, SHOW, Some(2022))
    }
}

fn seasons(seasons: &[u32]) -> Value {
    json!({"selection": {"seasons": seasons}, "future": false})
}

/// `Lantern Bay (2022)/Season 01/Lantern Bay - S01E01 [WEBDL-1080p].mkv`.
fn episode(code: &str, quality: &str) -> String {
    let season = &code[1..3];
    format!("{SHOW} (2022)/Season {season}/{SHOW} - {code} [WEBDL-{quality}].mkv")
}

fn web(code: &str, quality: &str) -> String {
    format!("Lantern.Bay.{code}.{quality}.WEB-DL-GRP")
}

/// A show's one Want from Not matched to Done, reopened by a season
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
    let mut taken = life.taken();
    taken.sort();
    assert_eq!(taken, s01, "a feed finds them");
    assert_eq!(life.word().await, "queued");
    life.downloading().await;
    assert_eq!(life.word().await, "downloading");
    life.complete().await;
    assert_eq!(
        life.media(),
        [episode("S01E01", "1080p"), episode("S01E02", "1080p")]
    );
    assert_eq!(life.word().await, "available", "season 2 is listed");
    assert_eq!(life.logged("title.completed").await, 1);

    // A click on season 2 on the show's page: no Profile, the same Want.
    life.feed
        .find(vec![unsized_release(&web("S02E01", "1080p"))]);
    let click = json!({"kind": "show", "name": SHOW, "year": 2022, "scope": seasons(&[2])});
    let clicked = life.call("title_create", click).await;
    assert_eq!(clicked["id"], life.want_id);
    assert_eq!(clicked["existed"], true);
    assert_eq!(clicked["scope"], seasons(&[1, 2]));
    assert_eq!(life.word().await, "missing", "reopened");
    let searches = life.feed.searches();
    life.run().await;
    assert_eq!(
        life.feed.searches(),
        searches + 1,
        "season 2 alone, at once"
    );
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
    assert_eq!(life.logged("title.completed").await, 2);

    // A new Profile keeps it Done; a Feed may still move a file up a Level.
    let uhd = json!({"kind": "show", "name": SHOW, "year": 2022, "profile_id": "uhd"});
    let changed = life.call("title_create", uhd).await;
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
    let added = life.taken();
    let once: BTreeSet<&String> = added.iter().collect();
    assert_eq!(
        once.len(),
        added.len(),
        "each release added once: {added:?}"
    );
    assert_eq!(life.logged("title.placed").await, 5);
    assert_eq!(
        life.want_events().await,
        [
            "title.requested",
            "title.completed",
            "title.scope_updated",
            "title.reopened: reopened",
            "title.completed",
            "title.profile_updated: profile hd → uhd · searching 4 for better",
        ],
    );
}

const HERON: &str = "Heron Point";

fn heron() -> TitleMetadata {
    TitleMetadata {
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
        ..TitleMetadata::new(Kind::Film, HERON, Some(2019))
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
/// and asked again, on the same id. The done Want's running upgrade reads its Download's own
/// word, as a Part's does, and the Want stays done.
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

    let again = life.call("title_create", asked.clone()).await;
    assert_eq!(again["id"], life.want_id);
    assert_eq!(again["change"], Value::Null, "nothing to change");

    let mut uhd = asked.clone();
    uhd["profile_id"] = json!("uhd");
    life.call("title_create", uhd).await;
    life.feed(&[&heron_at("2160p")]).await;
    assert_eq!(life.word().await, "queued", "the working word");
    for (state, word) in [
        (DownloadState::Paused, "paused"),
        (DownloadState::Error, "error"),
        (DownloadState::Downloading, "downloading"),
    ] {
        life.client_reads(state).await;
        assert_eq!(life.word().await, word, "the upgrade's word");
        let done = life.logged("title.completed").await;
        assert_eq!(done, 1, "{word}: still done");
    }
    life.complete().await;
    assert_eq!(life.media(), [film("2160p")]);
    assert_eq!(life.word().await, "available");

    life.call("title_cancel", json!({"title_id": life.title_id}))
        .await;
    assert_eq!(life.word().await, "canceled");
    let back = life.call("title_create", asked).await;
    assert_eq!(back["id"], life.want_id);
    assert_eq!(life.word().await, "available", "its file is still held");
    assert_eq!(life.media(), [film("2160p")], "canceling kept the file");

    assert_eq!(life.logged("title.placed").await, 2);
    assert_eq!(
        life.want_events().await,
        [
            "title.requested",
            "title.completed",
            "title.profile_updated: profile hd → uhd · searching 1 for better",
            "title.request_canceled",
            "title.scope_updated",
            "title.completed",
        ],
    );
}

/// A film with only a cinema date, as Radarr's service gives one with only a premiere.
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

/// A film of `name` with no date and no year: not out yet (6.1).
fn undated(name: &str) -> TitleMetadata {
    TitleMetadata {
        name: name.into(),
        year: None,
        parts: vec![PartMetadata::default()],
        ..heron()
    }
}

/// BEHAVIORS.md 6.9: a film with only a premiere is searched once that day has come, and
/// reads Missing until found. One premiering next year reads Unreleased. One with no date at
/// all and a past year is out and searched (6.1).
#[tokio::test(start_paused = true)]
async fn a_film_is_searched_once_its_premiere_or_its_year_is_past() {
    let next_year = date::year(&date::today()).unwrap() + 1;
    let past_year = TitleMetadata {
        year: Some(2004),
        ..undated("Saltmere")
    };
    for (case, film, word, searched) in [
        (
            "premiered in 2007",
            cinema_only("Saltmere", "2007-11-19"),
            "missing",
            true,
        ),
        (
            "premieres next year",
            cinema_only("Saltmere", &format!("{next_year}-06-22")),
            "unreleased",
            false,
        ),
        ("of 2004, no date", past_year, "missing", true),
    ] {
        let mut life = Life::film("Saltmere").await;
        life.source.lists(film);
        life.run().await;
        assert_eq!(life.word().await, word, "{case}");
        assert_eq!(life.feed.searches() > 0, searched, "{case}");
    }
}

/// BEHAVIORS.md 4.2: a Release named by the year of a film's premiere is taken, unless the
/// source lists another film of the name with that year. A refresh asks again.
#[tokio::test(start_paused = true)]
async fn a_release_named_by_the_premiere_year_is_taken_when_no_other_film_has_it() {
    let shown_early = || {
        let mut film = heron();
        film.name = "Saltmere".into();
        film.facts.premiere_year = Some(2018);
        film
    };
    let other = || TitleMetadata {
        year: Some(2018),
        ids: ExternalIds {
            tmdb_id: Some(900_777),
            ..ExternalIds::default()
        },
        name: "Saltmere".into(),
        ..heron()
    };
    let named = "Saltmere.2018.1080p.WEB-DL-GRP";
    for (case, matched, refreshed, taken) in [
        ("alone", vec![shown_early()], None, true),
        ("another", vec![shown_early(), other()], None, false),
        (
            "another since",
            vec![shown_early()],
            Some(vec![shown_early(), other()]),
            false,
        ),
        (
            "learned since",
            vec![TitleMetadata {
                name: "Saltmere".into(),
                ..heron()
            }],
            Some(vec![shown_early()]),
            true,
        ),
    ] {
        let asked = json!({"kind": "film", "name": "Saltmere", "year": 2019, "profile_id": "hd"});
        let mut life = Life::new(asked).await;
        life.source.lists_all(matched);
        life.run().await;
        if let Some(titles) = refreshed {
            life.source.lists_all(titles);
            let id = serde_json::from_value(life.title_id.clone()).unwrap();
            let bus = bowerbird_core::EventBus::default();
            bowerbird_metadata::refresh_cached(life.source.as_ref(), &life.store, &bus, id)
                .await
                .unwrap();
        }
        life.feed(&[named]).await;
        let expected: &[&str] = if taken { &[named] } else { &[] };
        assert_eq!(life.taken(), expected, "{case}");
    }
}

/// BEHAVIORS.md 6.1, 3.2: a film in cinemas since yesterday, with only a cam on the
/// Tracker, is searched once as it comes out, then left to the Feeds.
#[tokio::test(start_paused = true)]
async fn a_film_out_since_yesterday_with_nothing_acceptable_is_searched_once() {
    let yesterday = date::date(date::days(&date::today()).unwrap() - 1);
    let mut life = Life::film("Saltmere").await;
    life.feed
        .find(vec![unsized_release("Saltmere.2019.1080p.HDCAM-GRP")]);
    life.source.lists(cinema_only("Saltmere", &yesterday));
    life.run().await;
    assert_eq!(life.word().await, "missing");
    assert_eq!(life.feed.searches(), 1, "searched as it comes out");
    assert!(life.taken().is_empty(), "the cam is refused");

    for _ in 0..48 {
        life.now += 3600;
        life.run().await;
    }
    assert_eq!(life.feed.searches(), 1, "two days on");
}

/// BEHAVIORS.md 6.3: a film not out yet is looked up a day after its last lookup, the match
/// included, and not before. A digital date in the past, learned at one, makes it Missing, and it
/// is searched.
#[tokio::test(start_paused = true)]
async fn a_film_not_out_yet_is_looked_up_daily_until_it_is_out() {
    let mut life = Life::film("Saltmere").await;
    life.source.lists(undated("Saltmere"));
    life.run().await;
    assert_eq!(life.word().await, "unreleased", "matched");
    let matched = life.source.lookups();
    for (days, lookups) in [("half a", 0), ("a", 1), ("one and a half", 1), ("two", 2)] {
        life.now += DAY / 2;
        life.refresh(undated("Saltmere")).await;
        let made = life.source.lookups() - matched;
        assert_eq!(made, lookups, "{days} days after the match");
    }
    assert_eq!(life.word().await, "unreleased", "two days on");
    assert_eq!(life.feed.searches(), 0, "two days on");

    life.now += DAY;
    let yesterday = date::date(date::days(&date::today()).unwrap() - 1);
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
    assert_eq!(life.word().await, "missing", "the date learned");
    life.run().await;
    assert!(life.feed.searches() > 0, "searched once out");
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
        enabled: true,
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
    life.client.set_down(None);
    life.run().await;
    assert_eq!(life.taken(), [heron_at("1080p")], "added once it answers");
    assert_eq!(life.word().await, "queued");

    // A poll.
    life.downloading().await;
    life.go_down().await;
    life.outage(&[]).await;
    life.client.set_down(None);
    life.run().await;
    assert_eq!(life.word().await, "downloading");

    // The files of the complete Download.
    life.go_down().await;
    life.complete().await;
    life.outage(&[]).await;
    life.client.set_down(None);
    life.run().await;
    assert_eq!(life.media(), [film("1080p")]);
    assert_eq!(life.word().await, "available");

    // The removal once it has seeded an hour.
    life.now += 3600;
    life.go_down().await;
    life.outage(&[film("1080p")]).await;
    life.client.set_down(None);
    life.run().await;
    let fake_1 = ClientDownloadId::new("fake-1");
    assert_eq!(life.client.removed(), [fake_1], "removed once");
    assert_eq!(life.media(), [film("1080p")]);

    assert!(life.open_warnings().await.is_empty(), "closed");
    assert_eq!(life.logged("warning.raised").await, 4, "one per outage");
    assert_eq!(life.logged("title.refused").await, 0);
    assert_eq!(life.taken(), [heron_at("1080p")]);
}

impl Life {
    /// The client stops answering.
    async fn go_down(&mut self) {
        self.raised = self.logged("warning.raised").await;
        self.client.set_down(Some(down()));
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
        let raised = self.logged("warning.raised").await;
        assert_eq!(raised, self.raised + 1, "warned once");
        assert_eq!(self.client.removed(), [], "nothing removed");
        assert_eq!(self.media(), media, "nothing placed or lost");
    }

    async fn open_warnings(&self) -> Vec<bowerbird_core::Warning> {
        self.rig.open_warnings(WarningKind::ClientUnavailable).await
    }
}

impl Life {
    /// Stores an Automation as a save does.
    async fn automate(&self, item: Value) {
        self.automate_as("one", item).await;
    }

    async fn automate_as(&self, id: &'static str, item: Value) {
        let automation: bowerbird_automations::Automation = serde_json::from_value(item).unwrap();
        self.store
            .call(move |c| {
                let id = bowerbird_core::id::AutomationId::new(id);
                bowerbird_titles::testing::save_automation(c, &id, &automation)
            })
            .await
            .unwrap();
    }

    /// How many webhooks were asked for: this rig sends none.
    async fn webhooks(&self) -> u32 {
        (self.store)
            .call(|c| Ok(c.query_row("SELECT count(*) FROM webhook", [], |row| row.get(0))?))
            .await
            .unwrap()
    }

    async fn tags(&self) -> Vec<String> {
        let read = self
            .call("title_read", json!({"want_id": self.want_id}))
            .await;
        serde_json::from_value(read["want"]["title"]["tags"].clone()).unwrap()
    }
}

/// Each step a film passes on its way fires its trigger once, whether the search chose the
/// Release or a person did.
#[tokio::test]
async fn each_step_fires_its_trigger_once() {
    let name = "Saltmere.2019.1080p.WEB-DL.H.264-GRP";
    for by_hand in [false, true] {
        for (trigger, times) in [
            // Nobody picked its match.
            ("title.identified", 0),
            ("title.metadata_refreshed", 1),
            ("title.matched", 1),
            ("title.download_started", 1),
            // Not reached: a Download that just started has not stalled.
            ("title.download_stalled", 0),
        ] {
            let mut life = Life::film("Saltmere").await;
            life.automate(json!({
                "name": "Tell", "triggers": [trigger],
                "code": "fn run(event) { [webhook_send()] }",
                "webhook": {"url": "https://one.example/"},
            }))
            .await;
            life.source.lists(cinema_only("Saltmere", "2019-01-01"));
            if by_hand {
                life.run().await;
            }
            life.feed.find(vec![unsized_release(name)]);
            if by_hand {
                let pick = json!({"title_id": life.title_id, "release_name": name});
                life.try_call("title_set_pick", pick).await.unwrap();
            }
            for _ in 0..3 {
                life.run().await;
            }
            assert_eq!(life.word().await, "queued", "{trigger}, by hand {by_hand}");
            let fired = life.webhooks().await;
            assert_eq!(fired, times, "{trigger}, by hand {by_hand}");
        }
    }
}

/// `title.placed` fires once a file is placed, and the script reads the file and its Release. A
/// script that fails there keeps the Tags and holds up nothing.
#[tokio::test]
async fn a_placed_file_fires_title_placed() {
    for (code, tagged) in [
        (
            r#"fn run(event) { if event.title.files.len() == 1 && event.release.size_gb >= 0.0 { [tag_add("here")] } else { [] } }"#,
            true,
        ),
        (
            r#"fn run(event) { if event.title.files.len() > 0 { oops() } else { [] } }"#,
            false,
        ),
    ] {
        let mut life = Life::film("Saltmere").await;
        life.automate(json!({"name": "Here", "triggers": ["title.placed"], "code": code}))
            .await;
        life.feed.find(vec![unsized_release(
            "Saltmere.2019.1080p.WEB-DL.H.264-GRP",
        )]);
        life.source.lists(cinema_only("Saltmere", "2019-01-01"));
        life.run().await;
        assert!(!life.tags().await.contains(&"here".to_owned()));
        life.complete().await;
        life.run().await;
        assert_eq!(life.word().await, "available");
        assert_eq!(life.tags().await.contains(&"here".to_owned()), tagged);
        let warned = life.rig.open_warnings(WarningKind::AutomationFailed).await;
        assert_eq!(warned.len(), usize::from(!tagged), "{warned:?}");
    }
}

/// A Tag an Automation changes fires nothing again: at a placed file two that undo
/// each other, the second reading what the first gave, run once each, however long the worker
/// goes on. Each run asks for one webhook, so the webhooks count the runs.
#[tokio::test]
async fn a_tag_an_automation_changes_starts_no_run_again() {
    let mut life = Life::film("Saltmere").await;
    let hook = json!({"url": "https://one.example/"});
    for (id, has, other) in [("a", "there", "here"), ("b", "here", "there")] {
        let code = format!(
            r#"fn run(event) {{
                if event.title.files.len() == 0 {{ return []; }}
                let does = if event.title.tags.contains("{has}") || "{id}" == "a" {{
                    [tag_remove("{has}"), tag_add("{other}")]
                }} else {{ [] }};
                does + [webhook_send()]
            }}"#
        );
        let item = json!({"name": id, "triggers": ["title.metadata_refreshed", "title.placed"], "code": code, "webhook": hook});
        life.automate_as(id, item).await;
    }
    life.feed.find(vec![unsized_release(
        "Saltmere.2019.1080p.WEB-DL.H.264-GRP",
    )]);
    life.source.lists(cinema_only("Saltmere", "2019-01-01"));
    life.run().await;
    assert_eq!(life.webhooks().await, 0, "no file yet");
    life.complete().await;
    for round in 0..4 {
        life.run().await;
        assert_eq!(life.webhooks().await, 2, "once each, round {round}");
        let tags = life.tags().await;
        assert!(tags.contains(&"there".to_owned()), "{tags:?}");
        assert!(!tags.contains(&"here".to_owned()), "{tags:?}");
    }
}
