//! BEHAVIORS.md 4.13 and 4.16 to 4.23, a Release's numbers read in every Episode order
//! (#1733): the aired reading stands unless evidence rules it out. 4.15 and 4.31 to 4.49, a
//! season pack's file list (#1734).
//! Made-up shows from #1518's design, placed by the real Placer into a temp Media path.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(
    clippy::disallowed_methods,
    reason = "tests write their Downloads and read the Media path"
)]

mod common;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use bowerbird_core::fake::{FakeFeed, FakeMetadataSource};
use bowerbird_core::id::{ProfileId, TitleId, UserId};
use bowerbird_core::plugin::{
    ClientDownloadId, DownloadFile, EpisodeOrder, EpisodeOrderName, FeedPage, FetchedLink,
    IndexerProtocol, MetadataSource, OrderedEpisode, PageToken, PartMetadata, ReleaseDates,
    SearchQuery, ShowStatus, TitleMetadata, TitleQuery, TorrentFile,
};
use bowerbird_core::{
    CallContext, Caller, ExternalIds, Kind, OperationError, PartNumber, Registry, Release, Scope,
    Selection, Title,
};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_library::OwnFolders;
use bowerbird_placer::FilePlacer;
use bowerbird_rules::Profiles;
use bowerbird_wants::want::{self, NewWant};
use common::{WEEK, World};
use futures::FutureExt as _;
use futures::future::BoxFuture;
use serde_json::{Value, json};

fn profiles() -> Profiles {
    common::profiles(json!({"hd": {
        "levels": [{ "resolution": "720p" }],
        "choose_after": "0s",
    }}))
}

/// `(season, number, air date, episode id, name)`.
type Episode = (u32, u32, &'static str, u64, Option<&'static str>);

fn show(name: &str, episodes: &[Episode], orders: Vec<EpisodeOrder>) -> TitleMetadata {
    let parts = (episodes.iter())
        .map(|&(season, number, air, tvdb_id, name)| PartMetadata {
            season: Some(season),
            number: Some(number),
            name: name.map(str::to_owned),
            release_dates: ReleaseDates {
                air: Some(air.to_owned()),
                ..ReleaseDates::default()
            },
            running_minutes: Some(45),
            tvdb_id: Some(tvdb_id),
            ..PartMetadata::default()
        })
        .collect();
    TitleMetadata {
        kind: Kind::Show,
        status: None,
        name: name.into(),
        year: Some(2019),
        ids: ExternalIds {
            tmdb_id: Some(970_000 + u64::from(name.len() as u32)),
            ..ExternalIds::default()
        },
        parts,
        poster: None,
        aliases: Vec::new(),
        original_name: None,
        overview: None,
        facts: Default::default(),
        orders,
    }
}

/// `(season, number, episode id)` of one order.
fn order(order: EpisodeOrderName, episodes: &[(u32, u32, u64)]) -> EpisodeOrder {
    EpisodeOrder {
        order,
        episodes: (episodes.iter())
            .map(|&(season, number, tvdb_id)| OrderedEpisode {
                tvdb_id,
                season,
                number,
            })
            .collect(),
    }
}

/// Estate Kings: aired S1 and S2 of 4 in 2019 and 2020, then S3 of 10 dropped in one day.
/// Its streaming numbering, `alternate`, calls aired S3 its S1.
fn estate_kings() -> TitleMetadata {
    let mut episodes: Vec<Episode> = Vec::new();
    for number in 1..=4 {
        episodes.push((1, number, "2019-01-07", 100 + u64::from(number), None));
        episodes.push((2, number, "2020-01-07", 200 + u64::from(number), None));
    }
    for number in 1..=10 {
        let name = (number == 3).then_some("Open House");
        episodes.push((3, number, "2025-03-01", 300 + u64::from(number), name));
    }
    episodes.sort_by_key(|&(season, number, ..)| (season, number));
    let streaming: Vec<(u32, u32, u64)> = (1..=10).map(|n| (1, n, 300 + u64::from(n))).collect();
    show(
        "Estate Kings",
        &episodes,
        vec![order(EpisodeOrderName::Alternate, &streaming)],
    )
}

/// Room Nine: specials S0E1 and S0E2, aired S1 of 2, aired S3 of 5 weekly. `dvd` puts S0E1 at
/// its S3E1 and shifts aired S3 by one, and calls S0E2 its S4E1. `alternate` has a cut film
/// at S7E1 that no aired season has.
fn room_nine() -> TitleMetadata {
    let episodes: Vec<Episode> = vec![
        (0, 1, "2025-02-20", 1, None),
        (0, 2, "2025-04-20", 2, None),
        (1, 1, "2024-01-01", 11, None),
        (1, 2, "2024-01-08", 12, None),
        (3, 1, "2025-03-01", 31, Some("The Locked Door")),
        (3, 2, "2025-03-08", 32, None),
        (3, 3, "2025-03-15", 33, None),
        (3, 4, "2025-03-22", 34, None),
        (3, 5, "2025-03-29", 35, None),
    ];
    let dvd = [
        (3, 1, 1),
        (3, 2, 31),
        (3, 3, 32),
        (3, 4, 33),
        (3, 5, 34),
        (3, 6, 35),
        (4, 1, 2),
    ];
    show(
        "Room Nine",
        &episodes,
        vec![
            order(EpisodeOrderName::Dvd, &dvd),
            order(EpisodeOrderName::Alternate, &[(1, 1, 11), (7, 1, 999)]),
        ],
    )
}

/// Copper Street: one season of 6. `dvd` swaps E03 and E04, or, `agreeing`, numbers them as
/// aired. `orders` false: the source gives none.
fn copper_street(orders: bool, agreeing: bool) -> TitleMetadata {
    let episodes: Vec<Episode> = (1..=6)
        .map(|n| (1, n, "2024-02-05", 500 + u64::from(n), None))
        .collect();
    let swapped = |n: u32| match (agreeing, n) {
        (false, 3) => 4,
        (false, 4) => 3,
        _ => n,
    };
    let dvd: Vec<(u32, u32, u64)> = (1..=6)
        .map(|n| (1, swapped(n), 500 + u64::from(n)))
        .collect();
    let orders = if orders {
        vec![order(EpisodeOrderName::Dvd, &dvd)]
    } else {
        Vec::new()
    };
    show("Copper Street", &episodes, orders)
}

/// Harbor Lights: one weekly season of 6 from 2025-05-05. `dvd` swaps E03 and E04.
fn harbor_lights() -> TitleMetadata {
    const AIRED: [&str; 6] = [
        "2025-05-05",
        "2025-05-12",
        "2025-05-19",
        "2025-05-26",
        "2025-06-02",
        "2025-06-09",
    ];
    let episodes: Vec<Episode> = (1..=6)
        .map(|n| (1, n, AIRED[n as usize - 1], 700 + u64::from(n), None))
        .collect();
    let dvd = [(1, 3, 704), (1, 4, 703)];
    show(
        "Harbor Lights",
        &episodes,
        vec![order(EpisodeOrderName::Dvd, &dvd)],
    )
}

/// [`FakeMetadataSource`] whose Title a test can change, as a refresh then finds it.
struct Source(Mutex<FakeMetadataSource>);

impl MetadataSource for Source {
    fn search<'a>(
        &'a self,
        query: &'a TitleQuery,
    ) -> BoxFuture<'a, Result<Vec<TitleMetadata>, OperationError>> {
        let source = self.0.lock().unwrap().clone();
        async move { source.search(query).await }.boxed()
    }

    fn lookup<'a>(
        &'a self,
        kind: Kind,
        ids: &'a ExternalIds,
    ) -> BoxFuture<'a, Result<TitleMetadata, OperationError>> {
        let source = self.0.lock().unwrap().clone();
        async move { source.lookup(kind, ids).await }.boxed()
    }

    fn requests_sent(&self) -> u64 {
        0
    }
}

struct Lib {
    world: World,
    source: Arc<Source>,
    tracker: Arc<FakeFeed>,
    engine: Engine,
    title: TitleId,
    now: i64,
    completed: usize,
    /// Downloads added stay running.
    held: bool,
    /// A pack's videos by its Release name.
    videos: HashMap<String, Vec<String>>,
}

/// A season pack the Tracker finds: its videos, listed in a torrent file or behind a magnet.
struct Pack {
    name: &'static str,
    videos: Vec<String>,
    torrent: bool,
}

impl Pack {
    /// `S{season}E{n}` for each of `numbers`, named like the pack.
    fn new(name: &'static str, numbers: impl IntoIterator<Item = u32>, torrent: bool) -> Self {
        let (show, tags) = name.split_once(".S0").unwrap();
        let (season, tags) = tags.split_once('.').unwrap();
        let videos = (numbers.into_iter())
            .map(|n| format!("{show}.S0{season}E{n:02}.{tags}"))
            .collect();
        Self {
            name,
            videos,
            torrent,
        }
    }
}

/// A v1 torrent file listing `videos` under `name`.
fn torrent(name: &str, videos: &[String]) -> TorrentFile {
    let files: String = (videos.iter())
        .map(|video| {
            let path = format!("{video}.mkv");
            format!("d6:lengthi1e4:pathl{}:{path}ee", path.len())
        })
        .collect();
    let info = format!(
        "d5:filesl{files}e4:name{}:{name}12:piece lengthi16384e6:pieces20:{}e",
        name.len(),
        "0".repeat(20)
    );
    TorrentFile(format!("d4:info{info}e").into_bytes())
}

impl Lib {
    /// A Want for every episode of `metadata`, specials too, matched and searched once.
    async fn new(metadata: TitleMetadata, found: Vec<Release>) -> Self {
        Self::with_packs(metadata, found, Vec::new()).await
    }

    /// [`Lib::new`], the Tracker finding `packs` too.
    async fn with_packs(metadata: TitleMetadata, found: Vec<Release>, packs: Vec<Pack>) -> Self {
        Self::packed(metadata, found, packs, false).await
    }

    /// [`Lib::with_packs`], each Download left running while `held`.
    async fn packed(
        metadata: TitleMetadata,
        mut found: Vec<Release>,
        packs: Vec<Pack>,
        held: bool,
    ) -> Self {
        let tracker = FakeFeed::new(true);
        let mut videos = HashMap::new();
        for pack in packs {
            if pack.torrent {
                let file = torrent(pack.name, &pack.videos);
                (tracker.torrents.lock().unwrap()).insert(pack.name.to_owned(), file);
            }
            found.push(release(pack.name));
            videos.insert(pack.name.to_owned(), pack.videos);
        }
        tracker.find(found);
        let search = tracker.clone();
        Self::built(metadata, Selection::All, tracker, search, videos, held).await
    }

    /// A Want of `selection`, searched on `tag_search`, which answers from `tracker`;
    /// `videos` as on [`Lib`].
    async fn wanting(
        metadata: TitleMetadata,
        selection: Selection,
        tracker: Arc<FakeFeed>,
        tag_search: Arc<dyn IndexerProtocol>,
        videos: HashMap<String, Vec<String>>,
    ) -> Self {
        Self::built(metadata, selection, tracker, tag_search, videos, false).await
    }

    async fn built(
        metadata: TitleMetadata,
        selection: Selection,
        tracker: Arc<FakeFeed>,
        tag_search: Arc<dyn IndexerProtocol>,
        videos: HashMap<String, Vec<String>>,
        held: bool,
    ) -> Self {
        let mut world = World::with_media_paths(|dir| vec![("shows", dir.join("shows"))]);
        let own_folders = OwnFolders::state(world.dir.path())
            .with("engine.workspace_dir", world.path("workspaces"));
        world.library_config = world.library_config.clone().with_own_folders(own_folders);
        let name = metadata.name.clone();
        let source = Arc::new(Source(Mutex::new(FakeMetadataSource {
            titles: vec![metadata],
        })));
        let plugins = Plugins {
            metadata_source: source.clone(),
            indexers: common::indexers(vec![("tracker", tag_search)]),
            profiles: profiles(),
            placer: Arc::new(FilePlacer),
            ..world.plugins()
        };
        let engine = world.engine(world.settings(), plugins);
        let input = NewWant {
            kind: Kind::Show,
            name,
            year: Some(2019),
            ids: ExternalIds::default(),
            scope: Scope {
                selection,
                future: true,
                specials: true,
            },
            profile_id: ProfileId::new("hd"),
        };
        let bus = world.bus.clone();
        let want = (world.store)
            .call(move |c| want::add(c, &bus, input, "local"))
            .await
            .unwrap();
        let now = common::now();
        let mut lib = Self {
            world,
            source,
            tracker,
            engine,
            title: want.title.id,
            now,
            completed: 0,
            held,
            videos,
        };
        lib.engine.pace_at(now).await;
        lib.settle().await;
        lib
    }

    /// Runs every Job that can run, each Download completing, until nothing new is added.
    async fn settle(&mut self) {
        loop {
            for _ in 0..4 {
                self.now += 2;
                self.engine.pace_at(self.now).await;
                self.engine.tick_at(self.now).await.unwrap();
            }
            let before = self.completed;
            self.complete_added();
            for _ in 0..3 {
                self.engine.tick_at(self.now).await.unwrap();
            }
            if self.completed == before {
                break;
            }
        }
    }

    /// The Feed brings `name`, published at `published_at`.
    async fn publish(&mut self, name: &str, published_at: Option<&str>) {
        self.tracker.publish([Release {
            published_at: published_at.map(str::to_owned),
            ..release(name)
        }]);
        self.now += 16 * 60;
        self.engine.follow(self.now).await;
        self.settle().await;
    }

    /// Each Download added since completes with one video named as its Release, or with
    /// the videos `files` gives for it.
    fn complete_added(&mut self) {
        if self.held {
            return;
        }
        let added = self.world.client.added();
        for (index, release) in added.iter().enumerate().skip(self.completed) {
            let videos =
                (self.videos.get(&release.name).cloned()).unwrap_or_else(|| files(&release.name));
            let files = (videos.iter())
                .map(|video| {
                    let path = self
                        .world
                        .path(format!("downloads/{}/{video}.mkv", release.name));
                    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                    std::fs::write(&path, video.as_bytes()).unwrap();
                    DownloadFile {
                        path,
                        bytes: video.len() as u64,
                    }
                })
                .collect();
            let id = ClientDownloadId::new(format!("fake-{}", index + 1));
            self.world.client.complete(&id, files);
        }
        self.completed = added.len();
    }

    fn added(&self) -> Vec<String> {
        (self.world.client.added().into_iter())
            .map(|release| release.name)
            .collect()
    }

    /// Each live file as `S03E03 <- <release name>`, by the Part it is placed for.
    async fn placed(&self) -> Vec<String> {
        self.world
            .store
            .call(|c| {
                let mut statement = c.prepare(
                    "SELECT printf('S%02dE%02d <- %s', json_extract(part.body, '$.season'),
                         json_extract(part.body, '$.number'),
                         json_extract(media_file.body, '$.release_name'))
                     FROM media_file JOIN part ON part.id = media_file.part_id
                     WHERE json_extract(media_file.body, '$.replaced_by') IS NULL
                     ORDER BY 1",
                )?;
                let rows = statement.query_map([], |r| r.get::<_, String>(0))?;
                Ok(rows.collect::<Result<Vec<String>, _>>()?)
            })
            .await
            .unwrap()
    }

    /// The paths of the videos placed, under the show's folder.
    async fn paths(&self) -> Vec<String> {
        self.world
            .live()
            .await
            .into_iter()
            .map(|row| row.split_once(':').unwrap().1.to_owned())
            .collect()
    }

    fn registry(&self) -> Registry {
        self.world.registry_with(&profiles(), &self.engine)
    }

    async fn call(&self, name: &str, input: Value) -> Result<Value, OperationError> {
        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        self.registry().call(context, name, input).await
    }

    /// The reasons of every Job step about `name`.
    async fn reasons(&self, name: &str) -> Vec<String> {
        let jobs = self.call("job_list", json!({})).await.unwrap();
        let mut reasons = Vec::new();
        for job in jobs["items"].as_array().unwrap() {
            let got = (self.call("job_get", json!({"job_id": job["id"]})).await).unwrap();
            for step in got["steps"].as_array().unwrap() {
                if step["release_name"] == name {
                    reasons.push(step["reason"].as_str().unwrap().to_owned());
                }
            }
        }
        reasons
    }

    async fn listed(&self, season: u32, episode: u32, name: &str) -> Value {
        let input = json!({"title_id": self.title, "season": season, "episode": episode});
        let listed = self.call("release_list", input).await.unwrap();
        row(&listed, name).clone()
    }
}

fn release(name: &str) -> Release {
    common::release_from("tracker", name)
}

/// The videos a Download of `release` holds: a double episode's in two files.
fn files(release: &str) -> Vec<String> {
    match release.split_once("S01E03E04") {
        Some((show, tags)) => vec![format!("{show}S01E03{tags}"), format!("{show}S01E04{tags}")],
        None => vec![release.to_owned()],
    }
}

/// A WEB single published on the drop day of aired S3 is its episode, not aired S1E03,
/// which aired years before: Fresh. Its file is named by the Part's aired numbers.
#[tokio::test]
async fn a_fresh_single_in_streaming_numbers_is_the_new_episode() {
    let mut lib = Lib::new(estate_kings(), Vec::new()).await;
    let name = "Estate.Kings.S01E03.720p.WEB-DL-GRP";
    lib.publish(name, Some("2025-03-01T09:00:00Z")).await;
    assert_eq!(lib.placed().await, [format!("S03E03 <- {name}")]);
    assert_eq!(
        lib.paths().await,
        ["Estate Kings (2019)/Season 03/Estate Kings - S03E03 [WEBDL-720p].mkv"]
    );
}

/// The same name, published long after both readings aired, says nothing: the aired
/// reading stands, as before orders.
#[tokio::test]
async fn an_old_single_with_no_evidence_is_read_by_its_aired_numbers() {
    let mut lib = Lib::new(estate_kings(), Vec::new()).await;
    let name = "Estate.Kings.S01E03.720p.WEB-DL-GRP";
    lib.publish(name, Some("2025-09-01T09:00:00Z")).await;
    assert_eq!(lib.placed().await, [format!("S01E03 <- {name}")]);
}

/// Mutation: `read_as` left empty at Place: the S01E03 video is looked for under aired
/// S03E03's own numbers, finds none, and the Release is refused.
#[tokio::test]
async fn a_fresh_double_episode_places_each_file_by_its_reading() {
    let mut lib = Lib::new(estate_kings(), Vec::new()).await;
    let name = "Estate.Kings.S01E03E04.720p.WEB-DL-GRP";
    lib.publish(name, Some("2025-03-01T09:00:00Z")).await;
    assert_eq!(
        lib.placed().await,
        [format!("S03E03 <- {name}"), format!("S03E04 <- {name}")]
    );
}

/// #2544: `release_explain` given the Title reads a name by its `published_at` as Decide
/// does. With aired S01E03 held, a single published on the drop day is aired S03E03, which
/// holds nothing to compare; without the date it reads aired S01E03 and is held against its
/// file. Decide then places it at S03E03.
///
/// Mutation: `release_of` dropping `published_at`: the dated one is compared with S01E03.
#[tokio::test]
async fn release_explain_reads_a_name_by_its_published_date_as_decide_does() {
    let mut lib = Lib::new(estate_kings(), Vec::new()).await;
    let held = "Estate.Kings.S01E03.720p.WEB-DL-OLD";
    lib.publish(held, Some("2019-01-08T09:00:00Z")).await;
    assert_eq!(lib.placed().await, [format!("S01E03 <- {held}")]);
    let mut registry = lib.registry();
    bowerbird_rules::register(
        &mut registry,
        &profiles(),
        (
            bowerbird_wants::testing::default_languages(),
            lib.engine.place_unchecked_of(),
        ),
        want::title_of(lib.world.store.clone()),
        lib.engine.decide_of(),
    )
    .unwrap();
    let name = "Estate.Kings.S01E03.720p.WEB-DL-GRP";
    let drop_day = "2025-03-01T09:00:00Z";
    let mut upgrades = Vec::new();
    for published_at in [Some(drop_day), None] {
        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        let input = json!({
            "profile_id": "hd", "title_id": lib.title,
            "releases": [{ "name": name, "published_at": published_at }],
        });
        let explained = registry.call(context, "release_explain", input).await;
        upgrades.push(explained.unwrap()["releases"][0]["upgrade"]["parts"].clone());
    }
    assert_eq!(upgrades, [Value::Null, json!("S01E03")]);
    lib.publish(name, Some(drop_day)).await;
    assert!(
        (lib.placed().await).contains(&format!("S03E03 <- {name}")),
        "{:?}",
        lib.placed().await
    );
}

/// No aired S1E07; streaming numbering's S1E07 is aired S3E07 alone: Lone.
#[tokio::test]
async fn a_lone_number_is_taken_as_the_one_episode_it_reads_as() {
    let mut lib = Lib::new(estate_kings(), Vec::new()).await;
    let name = "Estate.Kings.S01E07.720p.WEB-DL-GRP";
    lib.publish(name, None).await;
    assert_eq!(lib.placed().await, [format!("S03E07 <- {name}")]);
}

/// Published 8 days before aired S3E01 aired, a day after the special aired: the time rule
/// rules out aired S3E01, and the special is the one reading out by then.
///
/// Mutation: the time rule off (`ruled_out` false) places it as S03E01.
#[tokio::test]
async fn a_single_published_before_its_aired_episode_aired_is_not_that_episode() {
    let mut lib = Lib::new(room_nine(), Vec::new()).await;
    let name = "Room.Nine.S03E01.720p.WEB-DL-GRP";
    lib.publish(name, Some("2025-02-21T09:00:00Z")).await;
    assert_eq!(lib.placed().await, [format!("S00E01 <- {name}")]);
}

/// The time rule points at the special, the title in the name at aired S3E01: Unsure.
#[tokio::test]
async fn evidence_that_disagrees_is_unsure() {
    let name = "Room.Nine.S03E01.The.Locked.Door.720p.WEB-DL-GRP";
    let published = Some("2025-02-21T09:00:00Z");
    let mut lib = Lib::new(room_nine(), Vec::new()).await;
    lib.publish(name, published).await;
    assert!(lib.added().is_empty(), "{:?}", lib.added());
    lib.tracker.find(vec![Release {
        published_at: published.map(str::to_owned),
        ..release(name)
    }]);
    let row = lib.listed(0, 1, name).await;
    assert_eq!(row["ruled_out"], "Unsure", "{row:#}");
}

/// Long after both aired, the episode's name in the Release names aired S3E03, not S1E03.
#[tokio::test]
async fn a_title_in_the_name_takes_its_reading() {
    let mut lib = Lib::new(estate_kings(), Vec::new()).await;
    let name = "Estate.Kings.S01E03.Open.House.720p.WEB-DL-GRP";
    lib.publish(name, Some("2025-09-01T09:00:00Z")).await;
    assert_eq!(lib.placed().await, [format!("S03E03 <- {name}")]);
}

/// No aired S4; `dvd`'s S4E1 is the special S0E2 alone. A special is never taken on a Lone
/// reading: Unsure, in the Job's steps and the episode's list. A hand pick from the
/// special's list settles it, and the file is placed as S00E02.
///
/// Mutation: the special check in the Lone branch removed: the search takes it and
/// `added` is not empty.
#[tokio::test]
async fn a_lone_special_is_unsure_until_a_hand_pick_settles_it() {
    let name = "Room.Nine.S04E01.720p.WEB-DL-GRP";
    let mut lib = Lib::new(room_nine(), vec![release(name)]).await;
    assert!(lib.added().is_empty(), "{:?}", lib.added());
    let jobs = lib.call("job_list", json!({})).await.unwrap();
    let mut reasons = Vec::new();
    for job in jobs["items"].as_array().unwrap() {
        let got = lib
            .call("job_get", json!({"job_id": job["id"]}))
            .await
            .unwrap();
        for step in got["steps"].as_array().unwrap() {
            if step["release_name"] == name {
                reasons.push(step["reason"].as_str().unwrap().to_owned());
            }
        }
    }
    assert!(
        reasons.contains(&"unsure: S00E02".to_owned()),
        "{reasons:?}"
    );
    let row = lib.listed(0, 2, name).await;
    assert_eq!(row["ruled_out"], "Unsure", "{row:#}");
    assert_eq!(row["pickable"], true, "{row:#}");

    let input = json!({"title_id": lib.title, "release_name": name});
    lib.call("want_search", input).await.unwrap();
    lib.settle().await;
    assert_eq!(lib.placed().await, [format!("S00E02 <- {name}")]);
}

/// `alternate`'s S7E1 is a cut film in no aired season: no wanted episode can be in it.
#[tokio::test]
async fn a_number_only_a_cut_film_has_names_no_part() {
    let name = "Room.Nine.S07E01.720p.WEB-DL-GRP";
    let lib = Lib::new(room_nine(), vec![release(name)]).await;
    assert!(lib.added().is_empty(), "{:?}", lib.added());
    let row = lib.listed(1, 1, name).await;
    assert_eq!(row["ruled_out"], "Other episodes", "{row:#}");
    assert_eq!(row["pickable"], false, "{row:#}");
}

/// The measured common case: a disc order that differs, Releases that follow the aired
/// order. Every Release is taken as a show with no orders, or orders that agree, takes it,
/// with the same Tracker calls.
#[tokio::test]
async fn a_disc_order_that_differs_takes_every_release_as_before() {
    let names: Vec<String> = (1..=6)
        .map(|n| format!("Copper.Street.S01E{n:02}.720p.WEB-DL-GRP"))
        .collect();
    let found: Vec<Release> = names.iter().map(|name| release(name)).collect();
    let mut seen = Vec::new();
    for (orders, agreeing) in [(false, false), (true, true), (true, false)] {
        let lib = Lib::new(copper_street(orders, agreeing), found.clone()).await;
        seen.push((lib.placed().await, lib.tracker.searches()));
    }
    let expected: Vec<String> = (1..=6)
        .map(|n| format!("S01E{n:02} <- Copper.Street.S01E{n:02}.720p.WEB-DL-GRP"))
        .collect();
    assert_eq!(seen[0].0, expected);
    assert_eq!(seen[1], seen[0], "orders that agree");
    assert_eq!(seen[2], seen[0], "a disc order that differs");
}

/// A late copy of last week's episode, out the day after this week's aired: Fresh points at
/// the disc reading, but the aired episode aired too lately for that to mean anything.
///
/// Mutation: `AIRED_LONG_AGO_DAYS` set to 0 places it as S01E04.
#[tokio::test]
async fn a_late_copy_of_last_weeks_episode_keeps_its_aired_numbers() {
    let mut lib = Lib::new(harbor_lights(), Vec::new()).await;
    let name = "Harbor.Lights.S01E03.720p.WEB-DL-GRP";
    lib.publish(name, Some("2025-05-27T09:00:00Z")).await;
    assert_eq!(lib.placed().await, [format!("S01E03 <- {name}")]);
}

/// Out ten days before its aired episode, and before the disc reading's aired too: no
/// reading had aired, so nothing is taken. Both readings stay Unsure, so the aired
/// episode's list offers it to pick by hand. With no orders it would be taken as S01E04.
///
/// Mutation: the aired reading dropped from the Unsure readings: the reason names S01E03
/// alone.
#[tokio::test]
async fn an_early_copy_no_reading_had_aired_for_is_unsure() {
    let name = "Harbor.Lights.S01E04.720p.WEB-DL-GRP";
    let found = Release {
        published_at: Some("2025-05-16T09:00:00Z".to_owned()),
        ..release(name)
    };
    let lib = Lib::new(harbor_lights(), vec![found]).await;
    assert!(lib.added().is_empty(), "{:?}", lib.added());
    let jobs = lib.call("job_list", json!({})).await.unwrap();
    let mut reasons = Vec::new();
    for job in jobs["items"].as_array().unwrap() {
        let got = lib
            .call("job_get", json!({"job_id": job["id"]}))
            .await
            .unwrap();
        for step in got["steps"].as_array().unwrap() {
            if step["release_name"] == name {
                reasons.push(step["reason"].as_str().unwrap().to_owned());
            }
        }
    }
    assert!(
        reasons.contains(&"unsure: S01E04 or S01E03".to_owned()),
        "{reasons:?}"
    );
    let row = lib.listed(1, 4, name).await;
    assert_eq!(row["ruled_out"], "Unsure", "{row:#}");
    assert_eq!(row["pickable"], true, "{row:#}");
}

/// A site's search by episode tag: a query for `S03E07` finds the names with that word, a query
/// for `S03` the names with a word `S03` or `S03E..`. It answers from `feed`'s Releases.
/// `loose`, as a full-text search that drops the tag, it answers them all.
struct TagSearch {
    feed: Arc<FakeFeed>,
    loose: bool,
}

impl TagSearch {
    fn offering(found: Vec<Release>, loose: bool) -> (Arc<FakeFeed>, Arc<Self>) {
        let feed = FakeFeed::new(false);
        feed.find(found);
        (feed.clone(), Arc::new(Self { feed, loose }))
    }
}

impl IndexerProtocol for TagSearch {
    fn search<'a>(
        &'a self,
        query: &'a SearchQuery,
    ) -> BoxFuture<'a, Result<Vec<Release>, OperationError>> {
        let tag = match (query.season, query.number) {
            (Some(season), Some(number)) => format!("S{season:02}E{number:02}"),
            (Some(season), None) => format!("S{season:02}"),
            _ => String::new(),
        };
        let loose = self.loose;
        let has_tag = move |release: &Release| {
            let tagged = |word: &str| {
                let word = word.to_ascii_uppercase();
                word == tag || (word.starts_with(&tag) && word[tag.len()..].starts_with('E'))
            };
            loose || (release.name.split(|c: char| !c.is_ascii_alphanumeric())).any(tagged)
        };
        let search = self.feed.search(query);
        Box::pin(async move {
            let found = search.await?;
            Ok(found.into_iter().filter(has_tag).collect())
        })
    }

    fn has_feed(&self) -> bool {
        false
    }

    fn priority(&self) -> Option<u32> {
        None
    }

    fn used_for(&self, _: &Title) -> bool {
        true
    }

    fn points(&self, _: Kind) -> i64 {
        0
    }

    fn feed_page<'a>(
        &'a self,
        next: Option<&'a PageToken>,
    ) -> BoxFuture<'a, Result<FeedPage, OperationError>> {
        self.feed.feed_page(next)
    }

    fn fetch_link<'a>(
        &'a self,
        release: &'a Release,
    ) -> BoxFuture<'a, Result<FetchedLink, OperationError>> {
        self.feed.fetch_link(release)
    }
}

fn episode(season: u32, number: u32) -> Selection {
    Selection::Chosen {
        seasons: std::iter::empty().collect(),
        parts: [PartNumber { season, number }].into_iter().collect(),
        seasonless: false,
    }
}

fn season(season: u32) -> Selection {
    Selection::Chosen {
        seasons: [season].into_iter().collect(),
        parts: std::iter::empty::<PartNumber>().collect(),
        seasonless: false,
    }
}

/// A Want of `selection` of `metadata`, searched on a [`TagSearch`] offering `names`.
async fn searched(metadata: TitleMetadata, selection: Selection, names: &[&str]) -> Lib {
    let (feed, site) = TagSearch::offering(names.iter().map(|name| release(name)).collect(), false);
    Lib::wanting(metadata, selection, feed, site, HashMap::new()).await
}

/// Each search's tag: `S03E07`, `S03`.
fn asked(lib: &Lib) -> Vec<String> {
    (lib.tracker.queries().into_iter())
        .map(|query| match (query.season, query.number) {
            (Some(season), Some(number)) => format!("S{season:02}E{number:02}"),
            (Some(season), None) => format!("S{season:02}"),
            _ => "name".to_owned(),
        })
        .collect()
}

/// Lantern Row: one season of 4. `dvd` swaps E01 and E02; `alternate` calls the season its S2.
fn lantern_row() -> TitleMetadata {
    let episodes: Vec<Episode> = (1..=4)
        .map(|n| (1, n, "2023-04-03", 800 + u64::from(n), None))
        .collect();
    let dvd = [(1, 2, 801), (1, 1, 802), (1, 3, 803), (1, 4, 804)];
    let alternate: Vec<(u32, u32, u64)> = (1..=4).map(|n| (2, n, 800 + u64::from(n))).collect();
    show(
        "Lantern Row",
        &episodes,
        vec![
            order(EpisodeOrderName::Dvd, &dvd),
            order(EpisodeOrderName::Alternate, &alternate),
        ],
    )
}

/// The common case: a show with no orders, one whose orders agree, and one whose disc order
/// differs while its Releases follow the aired order each search once and take the same file.
#[tokio::test]
async fn a_show_whose_releases_follow_the_aired_order_is_asked_once() {
    let names: Vec<String> = (1..=6)
        .map(|n| format!("Copper.Street.S01E{n:02}.720p.WEB-DL-GRP"))
        .collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let name = "Copper.Street.S01E03.720p.WEB-DL-GRP";
    for (orders, agreeing) in [(false, false), (true, true), (true, false)] {
        let lib = searched(copper_street(orders, agreeing), episode(1, 3), &names).await;
        let seen = (asked(&lib), lib.placed().await);
        let expected = (vec!["S01E03".to_owned()], vec![format!("S01E03 <- {name}")]);
        assert_eq!(seen, expected, "orders {orders}, agreeing {agreeing}");
    }
}

/// A season its orders keep in one season is asked once, though nothing is on offer.
#[tokio::test]
async fn a_season_its_orders_keep_whole_is_asked_once() {
    let lib = searched(copper_street(true, false), season(1), &[]).await;
    assert_eq!(asked(&lib), ["S01"]);
}

/// Three orders, three numbers for one episode: with nothing on offer, aired first, then
/// `dvd`, then `alternate`, then the aired season (#2784). Found by the aired query, asked
/// once.
///
/// Mutation: `queries_after` returning only the anime query asks once, not three times.
#[tokio::test]
async fn an_episode_three_orders_number_apart_is_asked_three_times_at_most() {
    let lib = searched(lantern_row(), episode(1, 1), &[]).await;
    assert_eq!(asked(&lib), ["S01E01", "S01E02", "S02E01", "S01"]);
    let name = "Lantern.Row.S01E01.720p.WEB-DL-GRP";
    let lib = searched(lantern_row(), episode(1, 1), &[name]).await;
    assert_eq!(asked(&lib), ["S01E01"]);
    assert_eq!(lib.placed().await, [format!("S01E01 <- {name}")]);
}

/// The season's `dvd` season is its aired one: only `alternate`'s S2 is asked after.
#[tokio::test]
async fn a_season_is_asked_by_each_season_another_order_gives_it() {
    let lib = searched(lantern_row(), season(1), &[]).await;
    assert_eq!(asked(&lib), ["S01", "S02"]);
}

/// #2763: one episode of a season numbered by year is asked as its season, then by each
/// other order's number. `dvd` keeps the year season, so it adds no `S1933E02`.
///
/// Mutations: `queries_after` asking `dvd`'s year season by number asks `S1933E02`; its
/// `single` read only from the query asks `alternate`'s `S05`, not `S05E01`.
#[tokio::test]
async fn an_episode_of_a_year_season_is_asked_as_the_season_then_by_other_orders() {
    let episodes: Vec<Episode> = (1..=2)
        .map(|n| (1933, n, "1933-04-03", 900 + u64::from(n), None))
        .collect();
    let dvd = [(1933, 2, 901), (1933, 1, 902)];
    let alternate = [(5, 1, 901), (5, 2, 902)];
    let metadata = show(
        "Merrie Reels",
        &episodes,
        vec![
            order(EpisodeOrderName::Dvd, &dvd),
            order(EpisodeOrderName::Alternate, &alternate),
        ],
    );
    let lib = searched(metadata, episode(1933, 1), &[]).await;
    assert_eq!(asked(&lib), ["S1933", "S05E01"]);
}

/// Aired S3E07 is streaming numbering's S1E07, which the aired order lacks: the aired query
/// finds nothing, the `alternate` query finds it, and it is placed under the aired numbers.
#[tokio::test]
async fn an_episode_is_found_by_another_orders_number() {
    let name = "Estate.Kings.S01E07.720p.WEB-DL-GRP";
    let lib = searched(estate_kings(), episode(3, 7), &[name]).await;
    assert_eq!(asked(&lib), ["S03E07", "S01E07"]);
    assert_eq!(lib.placed().await, [format!("S03E07 <- {name}")]);
    assert_eq!(
        lib.paths().await,
        ["Estate Kings (2019)/Season 03/Estate Kings - S03E07 [WEBDL-720p].mkv"]
    );
}

/// What another order's query finds is judged by the readings: an old `S01E03` is aired
/// S1E03, so the aired S3E03 Want takes nothing on the number alone.
#[tokio::test]
async fn another_orders_answer_that_reads_as_the_aired_episode_is_not_taken() {
    let found = Release {
        published_at: Some("2025-09-01T09:00:00Z".to_owned()),
        ..release("Estate.Kings.S01E03.720p.WEB-DL-GRP")
    };
    let (feed, site) = TagSearch::offering(vec![found], false);
    let lib = Lib::wanting(estate_kings(), episode(3, 3), feed, site, HashMap::new()).await;
    // Nothing held yet, the aired season is asked last (#2784).
    assert_eq!(asked(&lib), ["S03E03", "S01E03", "S03"]);
    assert!(lib.added().is_empty(), "{:?}", lib.added());
}

/// The aired query's answer already reads as the Part under another order: no further query.
///
/// Mutation: `any_held` reading with no orders asks `S01E07` too.
#[tokio::test]
async fn an_aired_answer_read_as_the_part_asks_no_more() {
    let name = "Estate.Kings.S01E07.720p.WEB-DL-GRP";
    let (feed, site) = TagSearch::offering(vec![release(name)], true);
    let lib = Lib::wanting(estate_kings(), episode(3, 7), feed, site, HashMap::new()).await;
    assert_eq!(asked(&lib), ["S03E07"]);
    assert_eq!(lib.placed().await, [format!("S03E07 <- {name}")]);
}

/// The early copy of [`an_early_copy_no_reading_had_aired_for_is_unsure`] reads as aired
/// S1E03 or S1E04: those two read Unsure beside Missing on the Title page, and no other.
/// Its judged step counts no Parts and its whole size: it holds one file, not two.
///
/// Mutation: `unsure` in `decide::missed` taking every Job Part marks all six.
#[tokio::test]
async fn a_part_with_only_unsure_releases_reads_unsure() {
    let name = "Harbor.Lights.S01E04.720p.WEB-DL-GRP";
    let found = Release {
        published_at: Some("2025-05-16T09:00:00Z".to_owned()),
        bytes: Some(900_000_000),
        ..release(name)
    };
    let lib = Lib::new(harbor_lights(), vec![found]).await;
    let jobs = lib.call("job_list", json!({})).await.unwrap();
    let mut judged = Vec::new();
    for job in jobs["items"].as_array().unwrap() {
        let got = (lib.call("job_get", json!({"job_id": job["id"]})).await).unwrap();
        for step in got["steps"].as_array().unwrap() {
            if step["release_name"] == name && step["detail"]["name"] == "judged" {
                judged.push((
                    step["detail"]["parts"].clone(),
                    step["detail"]["size"].clone(),
                ));
            }
        }
    }
    assert!(!judged.is_empty());
    for (parts, size) in judged {
        assert!(parts == 0 || parts == 1, "{parts}");
        assert_eq!(size, 900_000_000);
    }
    let input = json!({"title_id": lib.title, "seasons": [1]});
    let title = lib.call("title_get", input).await.unwrap();
    let parts = title["seasons"][0]["parts"].as_array().unwrap();
    let unsure: Vec<(u64, &str)> = (parts.iter())
        .filter(|part| part["unsure"] == true)
        .map(|part| {
            (
                part["number"].as_u64().unwrap(),
                part["state"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(unsure, [(3, "missing"), (4, "missing")], "{title:#}");
}

/// A Want of `selection` of `metadata`, searched on a [`TagSearch`] offering `packs`.
async fn searched_packs(
    metadata: TitleMetadata,
    selection: Selection,
    packs: Vec<Pack>,
    loose: bool,
) -> Lib {
    let found = packs.iter().map(|pack| release(pack.name)).collect();
    let (feed, site) = TagSearch::offering(found, loose);
    let mut videos = HashMap::new();
    for pack in packs {
        if pack.torrent {
            let file = torrent(pack.name, &pack.videos);
            (feed.torrents.lock().unwrap()).insert(pack.name.to_owned(), file);
        }
        videos.insert(pack.name.to_owned(), pack.videos);
    }
    Lib::wanting(metadata, selection, feed, site, videos).await
}

/// Aired S3 is streaming numbering's S1: the season is asked as `S03`, then as `S01`, which
/// finds the pack. Its aired S1 holds none of the Job's episodes, and `alternate`'s S1 holds
/// them all, so Decide lets it through. Its torrent file lists ten files, which aired S1
/// lacks: they are placed under aired S3's numbers.
///
/// Mutation: `held` reading a pack by its aired season alone: nothing is added.
#[tokio::test]
async fn a_season_is_asked_by_another_orders_season_after_the_aired_one() {
    let name = "Estate.Kings.S01.720p.WEB-DL-GRP";
    let pack = Pack::new(name, 1..=10, true);
    let lib = searched_packs(estate_kings(), season(3), vec![pack], false).await;
    assert_eq!(asked(&lib), ["S03", "S01"]);
    assert_eq!(lib.placed().await, placed_season(3, 1..=10, name));
    let paths = lib.paths().await;
    let seventh = "Estate Kings (2019)/Season 03/Estate Kings - S03E07 [WEBDL-720p].mkv";
    assert!(paths.contains(&seventh.to_owned()), "{paths:?}");
    // Searches, links fetched, adds, then the client's reads.
    assert_eq!(calls(&lib)[..3], [2, 1, 1]);
}

/// The same name, but its four files are aired S1's own: the list does not rule the aired
/// reading out, so nothing is placed on the name's numbers. One torrent file is fetched and
/// nothing is added. The Refusal keeps a later search from fetching it again.
///
/// Mutation: `file_list` reading `Aired` as the Job's for such a pack: the four files are
/// placed, or refused at Place, after an add.
#[tokio::test]
async fn a_pack_let_through_whose_files_are_its_aired_season_is_refused_once() {
    let name = "Estate.Kings.S01.720p.WEB-DL-GRP";
    let pack = Pack::new(name, 1..=4, true);
    let mut lib = searched_packs(estate_kings(), season(3), vec![pack], false).await;
    assert!(lib.added().is_empty(), "{:?}", lib.added());
    assert!(lib.placed().await.is_empty());
    let reasons = lib.reasons(name).await;
    let refused = "its files are S01E01 to S01E04".to_owned();
    assert!(reasons.contains(&refused), "{reasons:?}");
    assert_eq!(calls(&lib)[1], 1, "one torrent file fetched");

    let input = json!({"title_id": lib.title});
    lib.call("want_search", input).await.unwrap();
    lib.settle().await;
    assert_eq!(calls(&lib)[1], 1, "not fetched again");
    assert!(lib.added().is_empty(), "{:?}", lib.added());
}

/// Files that carry no episode numbers place nothing: the pack is refused.
///
/// Mutation: `file_list` reading `Aired` as the Job's for such a pack: it is added.
#[tokio::test]
async fn a_pack_let_through_whose_files_name_no_episode_is_refused() {
    let name = "Estate.Kings.S01.720p.WEB-DL-GRP";
    let pack = Pack {
        name,
        videos: vec!["Estate.Kings.Making.Of.720p.WEB-DL-GRP".to_owned()],
        torrent: true,
    };
    let lib = searched_packs(estate_kings(), season(3), vec![pack], false).await;
    assert!(lib.added().is_empty(), "{:?}", lib.added());
    let reasons = lib.reasons(name).await;
    let refused = "its files name no episode".to_owned();
    assert!(reasons.contains(&refused), "{reasons:?}");
}

/// A magnet's list is known only once it downloads: the pack is Unsure, nothing is added,
/// and the episode's list offers it to pick. A pick downloads it, and its files are placed
/// under aired S3's numbers.
///
/// Mutation: the magnet check at Fetch removed: the pack is added without a pick.
#[tokio::test]
async fn a_magnet_let_through_waits_for_a_pick() {
    let name = "Estate.Kings.S01.720p.WEB-DL-GRP";
    let pack = Pack::new(name, 1..=10, false);
    // Loose: an episode's tag finds no season pack.
    let mut lib = searched_packs(estate_kings(), season(3), vec![pack], true).await;
    assert!(lib.added().is_empty(), "{:?}", lib.added());
    let row = lib.listed(3, 1, name).await;
    assert_eq!(row["ruled_out"], "Unsure", "{row:#}");
    assert_eq!(row["pickable"], true, "{row:#}");

    let input = json!({"title_id": lib.title, "release_name": name});
    lib.call("want_search", input).await.unwrap();
    lib.settle().await;
    assert_eq!(lib.placed().await, placed_season(3, 1..=10, name));
}

/// A Want of `selection` of Estate Kings, searched once with nothing on offer; then the
/// Tracker offers `pack` as a torrent file, and a person picks it by name with no list.
async fn picked_by_name(selection: Selection, pack: Pack) -> Lib {
    let mut lib = searched_packs(estate_kings(), selection, Vec::new(), false).await;
    let file = torrent(pack.name, &pack.videos);
    (lib.tracker.torrents.lock().unwrap()).insert(pack.name.to_owned(), file);
    lib.tracker.find(vec![release(pack.name)]);
    lib.videos.insert(pack.name.to_owned(), pack.videos);
    let input = json!({"title_id": lib.title, "release_name": pack.name});
    lib.call("want_search", input).await.unwrap();
    lib.settle().await;
    lib
}

/// Each episode's state in `season`, by number.
async fn states(lib: &Lib, season: u32) -> Vec<String> {
    let input = json!({"title_id": lib.title, "seasons": [season]});
    let title = lib.call("title_get", input).await.unwrap();
    (title["seasons"][0]["parts"].as_array().unwrap().iter())
        .map(|part| part["state"].as_str().unwrap().to_owned())
        .collect()
}

/// A pick by name of an `S01` pack when the Want leaves out aired S1 and covers aired S3,
/// `alternate`'s S1: the pick asks for aired S3, searched as `S01`, and aired S1 stays
/// skipped. Its ten files are placed under aired S3's numbers.
///
/// Mutations: `pick::named` reading a pack by its aired season alone: aired S1 reads
/// missing. Searching by the Parts asked: `S03` is asked before `S01` again.
#[tokio::test]
async fn a_pick_by_name_reads_a_pack_as_decide_does() {
    let name = "Estate.Kings.S01.720p.WEB-DL-GRP";
    let lib = picked_by_name(season(3), Pack::new(name, 1..=10, true)).await;
    assert_eq!(asked(&lib), ["S03", "S01", "S01"]);
    assert_eq!(lib.placed().await, placed_season(3, 1..=10, name));
    assert_eq!(states(&lib, 1).await, ["skipped"; 4]);
    assert_eq!(calls(&lib)[..3], [3, 1, 1]);
}

/// The same pick, but its four files are aired S1's own: nothing is placed on the name's
/// numbers. The pick is refused after one torrent file, and aired S1 stays skipped.
#[tokio::test]
async fn a_pick_by_name_of_a_pack_whose_files_are_its_aired_season_is_refused() {
    let name = "Estate.Kings.S01.720p.WEB-DL-GRP";
    let lib = picked_by_name(season(3), Pack::new(name, 1..=4, true)).await;
    assert!(lib.added().is_empty(), "{:?}", lib.added());
    let reasons = lib.reasons(name).await;
    let refused = "its files are S01E01 to S01E04".to_owned();
    assert!(reasons.contains(&refused), "{reasons:?}");
    assert_eq!(states(&lib, 1).await, ["skipped"; 4]);
}

/// Estate Kings whose `alternate` calls aired S3 its S5, a number no aired season has.
fn estate_kings_with_s5() -> TitleMetadata {
    let mut metadata = estate_kings();
    for episode in &mut metadata.orders[0].episodes {
        episode.season = 5;
    }
    metadata
}

/// A pick by name, with no list, of an `S05` pack of [`estate_kings_with_s5`]: no aired
/// season has S5, so the pick is refused before any search. Nothing is fetched or added.
///
/// Mutation: `pick::named` reading such a pack through `pack_parts`: the pick is taken.
#[tokio::test]
async fn a_pick_by_name_of_a_pack_no_aired_season_has_is_refused() {
    let name = "Estate.Kings.S05.720p.WEB-DL-GRP";
    let pack = Pack::new(name, 1..=10, true);
    let mut lib = searched_packs(estate_kings_with_s5(), season(3), Vec::new(), false).await;
    let searches = calls(&lib)[0];
    let file = torrent(pack.name, &pack.videos);
    (lib.tracker.torrents.lock().unwrap()).insert(name.to_owned(), file);
    lib.tracker.find(vec![release(name)]);
    lib.videos.insert(name.to_owned(), pack.videos);
    let input = json!({"title_id": lib.title, "release_name": name});
    let picked = lib.call("want_search", input).await;
    lib.settle().await;
    let refused = picked.unwrap_err();
    assert!(refused.message.contains("names no season"), "{refused:?}");
    assert_eq!(calls(&lib)[..3], [searches, 0, 0]);
    assert_eq!(states(&lib, 3).await, ["missing"; 10]);
}

/// The common case: the Want covers aired S1, so the pick of its pack asks for aired S1 as
/// before, with one `S01` search, and its files are placed there.
#[tokio::test]
async fn a_pick_by_name_of_a_covered_aired_season_is_taken_as_before() {
    let name = "Estate.Kings.S01.720p.WEB-DL-GRP";
    let lib = picked_by_name(season(1), Pack::new(name, 1..=4, true)).await;
    assert_eq!(asked(&lib), ["S01", "S01"]);
    assert_eq!(lib.placed().await, placed_season(1, 1..=4, name));
    assert_eq!(calls(&lib)[..3], [2, 1, 1]);
}

/// Estate Kings with a `dvd` order whose S1 is aired S1, S2 and S3E01 to E02: an aired S2
/// Want lets the aired S1 pack through, as `dvd`'s S1. Its four files are aired S1's: the
/// Release is refused, and aired S2's own pack is taken.
///
/// Mutation: `file_list` taking an aired list as the Job's for such a pack: aired S1 is added.
#[tokio::test]
async fn a_disc_season_spanning_aired_seasons_costs_one_torrent_file() {
    let aired_one = "Estate.Kings.S01.720p.WEB-DL-GRP";
    let aired_two = "Estate.Kings.S02.720p.WEB-DL-GRP";
    let mut videos = HashMap::new();
    let mut found = Vec::new();
    for (name, seeders) in [(aired_one, 500), (aired_two, 5)] {
        let pack = Pack::new(name, 1..=4, true);
        videos.insert(name.to_owned(), pack.videos);
        // Better seeded: the aired S1 pack is fetched first.
        found.push(Release {
            seeders: Some(seeders),
            ..release(name)
        });
    }
    let (feed, site) = TagSearch::offering(found, true);
    for (name, pack) in &videos {
        (feed.torrents.lock().unwrap()).insert(name.clone(), torrent(name, pack));
    }
    let lib = Lib::wanting(estate_kings_with_dvd(), season(2), feed, site, videos).await;
    assert_eq!(lib.placed().await, placed_season(2, 1..=4, aired_two));
    assert_eq!(lib.added(), [aired_two]);
    assert_eq!(calls(&lib)[1], 2, "one torrent file each");
}

/// Estate Kings with a `dvd` order whose S1 is aired S1, S2 and S3E01 to E02: ten
/// episodes, as `alternate`'s S1 is.
fn estate_kings_with_dvd() -> TitleMetadata {
    let mut metadata = estate_kings();
    let dvd: Vec<(u32, u32, u64)> = [101, 102, 103, 104, 201, 202, 203, 204, 301, 302]
        .into_iter()
        .zip(1..)
        .map(|(tvdb_id, number)| (1, number, tvdb_id))
        .collect();
    metadata.orders.push(order(EpisodeOrderName::Dvd, &dvd));
    metadata
}

/// Parcel Planet: aired S6 of 26 from 2015, then S7 of 4. `alternate` S6 holds 16 cut films in
/// no aired season, and its S7 is aired S7. With `airing`, aired S6 is the last season of a
/// running show, and `alternate` S7 is its last 4.
fn parcel_planet(airing: bool) -> TitleMetadata {
    let mut episodes: Vec<Episode> = Vec::new();
    for number in 1..=26 {
        episodes.push((6, number, "2015-01-05", 600 + u64::from(number), None));
    }
    let mut alternate: Vec<(u32, u32, u64)> =
        (1..=16).map(|n| (6, n, 9000 + u64::from(n))).collect();
    if airing {
        alternate.extend((1..=4).map(|n| (7, n, 622 + u64::from(n))));
    } else {
        for number in 1..=4 {
            episodes.push((7, number, "2016-01-04", 700 + u64::from(number), None));
        }
        alternate.extend((1..=4).map(|n| (7, n, 700 + u64::from(n))));
    }
    show(
        "Parcel Planet",
        &episodes,
        vec![order(EpisodeOrderName::Alternate, &alternate)],
    )
}

/// `S06E01 <- name` for each of `numbers`.
fn placed_season(season: u32, numbers: impl IntoIterator<Item = u32>, name: &str) -> Vec<String> {
    (numbers.into_iter())
        .map(|n| format!("S{season:02}E{n:02} <- {name}"))
        .collect()
}

/// Every Tracker and download client call: searches, links fetched, adds and client reads.
fn calls(lib: &Lib) -> [usize; 6] {
    let client = &lib.world.client;
    [
        lib.tracker.searches(),
        lib.tracker.fetched.lock().unwrap().len(),
        client.added().len(),
        client.downloads_calls(),
        client.list_calls(),
        client.files_calls(),
    ]
}

/// Aired S1 has 4 episodes, the torrent file lists 10: the aired reading is out, and
/// `alternate`'s S1, aired S3, holds every file. The Job moves to aired S3's Parts, and
/// each file is placed under its aired numbers. Aired S1 goes back to missing, and the
/// pack is never added for it again.
///
/// Mutation: `read_pack` keeping the aired reading when a number lacks it: aired S1 is
/// placed from E01 to E04.
#[tokio::test]
async fn a_pack_whose_files_its_aired_season_lacks_is_the_season_another_order_names() {
    let name = "Estate.Kings.S01.720p.WEB-DL-GRP";
    let pack = Pack::new(name, 1..=10, true);
    let lib = Lib::with_packs(estate_kings(), Vec::new(), vec![pack]).await;
    assert_eq!(lib.placed().await, placed_season(3, 1..=10, name));
    assert_eq!(lib.added(), [name]);
    let reasons = lib.reasons(name).await;
    let moved = "its files are S03E01 to S03E10".to_owned();
    assert!(reasons.contains(&moved), "{reasons:?}");
    let paths = lib.paths().await;
    let seventh = "Estate Kings (2019)/Season 03/Estate Kings - S03E07 [WEBDL-720p].mkv";
    assert!(paths.contains(&seventh.to_owned()), "{paths:?}");
}

/// The same pack behind a magnet: its list is known once the Download completes, and is
/// read there, before anything is placed.
#[tokio::test]
async fn a_magnets_pack_is_read_once_its_files_are_known() {
    let name = "Estate.Kings.S01.720p.WEB-DL-GRP";
    let pack = Pack::new(name, 1..=10, false);
    let lib = Lib::with_packs(estate_kings(), Vec::new(), vec![pack]).await;
    assert_eq!(lib.placed().await, placed_season(3, 1..=10, name));
}

/// Both `alternate` and `dvd` have a S1 of 10: Unsure, nothing added, and the aired
/// episode's list offers it to pick. A hand pick from aired S1E01's list settles it as
/// the one reading that holds S1E01, `dvd`'s.
///
/// Mutation: `read_pack` taking the first fitting order: it is added at once.
#[tokio::test]
async fn a_pack_that_fits_two_other_orders_is_unsure_until_a_pick() {
    let name = "Estate.Kings.S01.720p.WEB-DL-GRP";
    let pack = Pack::new(name, 1..=10, true);
    let mut lib = Lib::with_packs(estate_kings_with_dvd(), Vec::new(), vec![pack]).await;
    assert!(lib.added().is_empty(), "{:?}", lib.added());
    let reasons = lib.reasons(name).await;
    let unsure = "unsure: S03E01 to S03E10 or S01E01 to S03E02".to_owned();
    assert!(reasons.contains(&unsure), "{reasons:?}");
    let row = lib.listed(1, 1, name).await;
    assert_eq!(row["ruled_out"], "Unsure", "{row:#}");
    assert_eq!(row["pickable"], true, "{row:#}");

    let input = json!({"title_id": lib.title, "release_name": name});
    lib.call("want_search", input).await.unwrap();
    lib.settle().await;
    let mut expected = placed_season(1, 1..=4, name);
    expected.extend(placed_season(2, 1..=4, name));
    expected.extend(placed_season(3, 1..=2, name));
    assert_eq!(lib.placed().await, expected);
}

/// 16 files, a whole `alternate` S6 of cut films, and only part of an aired S6 of 26 that
/// finished airing: Unsure, nothing added.
///
/// Mutation: `part_of_finished` always false: aired S6E01 to E16 are placed.
#[tokio::test]
async fn a_whole_season_of_another_order_inside_a_finished_aired_season_is_unsure() {
    s06_pack_is_unsure(parcel_planet(false)).await;
}

/// The 16-file S6 pack is Unsure and nothing is added.
async fn s06_pack_is_unsure(metadata: TitleMetadata) {
    let name = "Parcel.Planet.S06.720p.WEB-DL-GRP";
    let pack = Pack::new(name, 1..=16, true);
    let lib = Lib::with_packs(metadata, Vec::new(), vec![pack]).await;
    assert!(lib.added().is_empty(), "{:?}", lib.added());
    let reasons = lib.reasons(name).await;
    let unsure = "unsure: S06E01 to S06E16 or alternate S06E01 to alternate S06E16".to_owned();
    assert!(reasons.contains(&unsure), "{reasons:?}");
}

/// The same 16 files while aired S6 may still be airing: the last season of a running show.
/// Taken as a show with no orders takes it, with the same Tracker and download client calls.
///
/// Mutation: `part_of_finished` not asking for a later season: nothing is placed with orders.
#[tokio::test]
async fn a_half_pack_of_a_season_still_airing_is_taken_as_today() {
    let name = "Parcel.Planet.S06.720p.WEB-DL-GRP";
    let mut seen = Vec::new();
    for orders in [false, true] {
        let mut metadata = parcel_planet(true);
        if !orders {
            metadata.orders.clear();
        }
        let pack = Pack::new(name, 1..=16, true);
        let lib = Lib::with_packs(metadata, Vec::new(), vec![pack]).await;
        seen.push((lib.placed().await, calls(&lib)));
    }
    assert_eq!(seen[0].0, placed_season(6, 1..=16, name));
    assert_eq!(seen[1], seen[0]);
}

/// [`parcel_planet`]'s finished S6 with S6E20 undated (#1842): between aired ones, it is out
/// by 6.10, so S6 is finished and the 16 files are Unsure.
///
/// Mutation: `part_of_finished` reading the bare air date: S6E01 to E16 are placed.
#[tokio::test]
async fn an_undated_episode_between_aired_ones_leaves_its_season_finished() {
    let mut metadata = parcel_planet(false);
    (metadata.parts.iter_mut())
        .filter(|part| part.season == Some(6) && part.number == Some(20))
        .for_each(|part| part.release_dates = ReleaseDates::default());
    s06_pack_is_unsure(metadata).await;
}

/// Aired S3 has 5, `dvd`'s S3 has 6 and starts with the special: the fit would place the
/// special inside a season, so the pack is held whole.
///
/// Mutation: `places_a_special` always false: the pack is added.
#[tokio::test]
async fn a_pack_whose_fit_would_place_a_special_is_held() {
    let name = "Room.Nine.S03.720p.WEB-DL-GRP";
    let pack = Pack::new(name, 1..=6, true);
    let lib = Lib::with_packs(room_nine(), Vec::new(), vec![pack]).await;
    assert!(lib.added().is_empty(), "{:?}", lib.added());
    let reasons = lib.reasons(name).await;
    let unsure = "unsure: S00E01 to S03E05".to_owned();
    assert!(reasons.contains(&unsure), "{reasons:?}");
}

/// An ordinary show's pack, by torrent file and by magnet: with no orders, orders that
/// agree, or a disc order that swaps two episodes, it is placed the same, with the same
/// calls.
#[tokio::test]
async fn an_ordinary_shows_pack_is_taken_as_before() {
    let name = "Copper.Street.S01.720p.WEB-DL-GRP";
    for torrent in [true, false] {
        let mut seen = Vec::new();
        for (orders, agreeing) in [(false, false), (true, true), (true, false)] {
            let pack = Pack::new(name, 1..=6, torrent);
            let metadata = copper_street(orders, agreeing);
            let lib = Lib::with_packs(metadata, Vec::new(), vec![pack]).await;
            seen.push((lib.placed().await, calls(&lib)));
        }
        assert_eq!(
            seen[0].0,
            placed_season(1, 1..=6, name),
            "torrent {torrent}"
        );
        assert_eq!(seen[1], seen[0], "orders that agree, torrent {torrent}");
        assert_eq!(
            seen[2], seen[0],
            "a disc order that differs, torrent {torrent}"
        );
    }
}

/// [`parcel_planet`]'s 16-file pack, added while aired S6 may still be airing. The source then
/// says the show ended, a refresh finds it, and the Download completes after.
async fn parcel_pack_ending_during_download(torrent: bool) -> Lib {
    let name = "Parcel.Planet.S06.720p.WEB-DL-GRP";
    let pack = Pack::new(name, 1..=16, torrent);
    let mut lib = Lib::packed(parcel_planet(true), Vec::new(), vec![pack], true).await;
    assert_eq!(lib.added(), [name], "added before the show ends");
    let ended = TitleMetadata {
        status: Some(ShowStatus::Ended),
        ..parcel_planet(true)
    };
    *lib.source.0.lock().unwrap() = FakeMetadataSource {
        titles: vec![ended],
    };
    lib.now += WEEK;
    lib.engine
        .refresh_titles_since(lib.now, false)
        .await
        .unwrap();
    lib.settle().await;
    let input = json!({"title_id": lib.title});
    let title = lib.call("title_get", input).await.unwrap();
    assert_eq!(
        title["title"]["status"], "ended",
        "the refresh read the end"
    );
    lib.held = false;
    lib.settle().await;
    lib
}

/// Read at Fetch while aired S6 may still be airing, the torrent file's pack is taken by its
/// aired numbers. The show ends during the Download: the reading at Fetch stands at
/// completion, and the pack is placed (#1749).
///
/// Mutation: `watch` reading a torrent file's list again: the pack is refused Unsure once
/// it downloaded, and nothing is placed.
#[tokio::test]
async fn a_torrent_packs_reading_at_fetch_stands_once_its_season_closes() {
    let name = "Parcel.Planet.S06.720p.WEB-DL-GRP";
    let lib = parcel_pack_ending_during_download(true).await;
    assert_eq!(lib.placed().await, placed_season(6, 1..=16, name));
    assert_eq!(lib.added(), [name]);
}

/// The same pack behind a magnet: its list is first known at completion, read with the
/// season closed, and the pack is Unsure. Nothing is placed.
///
/// Mutation: `watch` reading no list at completion: the pack is placed.
#[tokio::test]
async fn a_magnets_pack_is_read_at_completion_with_the_season_as_it_is_then() {
    let name = "Parcel.Planet.S06.720p.WEB-DL-GRP";
    let lib = parcel_pack_ending_during_download(false).await;
    assert!(lib.placed().await.is_empty(), "{:?}", lib.placed().await);
    let reasons = lib.reasons(name).await;
    let unsure = "unsure: S06E01 to S06E16 or alternate S06E01 to alternate S06E16".to_owned();
    assert!(reasons.contains(&unsure), "{reasons:?}");
}

/// `release_list` for `at`, and the tags it asked the Tracker.
async fn list_asking(lib: &Lib, at: Value) -> (Value, Vec<String>) {
    let before = asked(lib).len();
    let listed = lib.call("release_list", at).await.unwrap();
    (listed, asked(lib).split_off(before))
}

/// `listed`'s row for `name`.
fn row<'a>(listed: &'a Value, name: &str) -> &'a Value {
    (listed["releases"].as_array().unwrap().iter())
        .find(|row| row["name"] == name)
        .unwrap_or_else(|| panic!("{name} not listed: {listed:#}"))
}

/// An episode's list asks as a search does: aired S3E07 as `S03E07`, then as `alternate`'s
/// `S01E07`, which finds it. The aired season 1 Job took nothing: S1 has no E07. The common
/// case lists by one call.
#[tokio::test]
async fn an_episodes_list_asks_another_orders_number_after_the_aired_one() {
    let name = "Estate.Kings.S01E07.720p.WEB-DL-GRP";
    let lib = searched(estate_kings(), season(1), &[name]).await;
    assert!(lib.added().is_empty(), "{:?}", lib.added());
    let at = json!({"title_id": lib.title, "season": 3, "episode": 7});
    let (listed, asked) = list_asking(&lib, at).await;
    assert_eq!(asked, ["S03E07", "S01E07"]);
    let found = row(&listed, name);
    assert_eq!(found["ruled_out"], Value::Null, "{found:#}");
    assert_eq!(found["pickable"], true, "{found:#}");

    let name = "Copper.Street.S01E04.720p.WEB-DL-GRP";
    for (orders, agreeing) in [(false, false), (true, true), (true, false)] {
        let lib = searched(copper_street(orders, agreeing), episode(1, 3), &[name]).await;
        let at = json!({"title_id": lib.title, "season": 1, "episode": 4});
        let (listed, asked) = list_asking(&lib, at).await;
        assert_eq!(asked, ["S01E04"], "orders {orders}, agreeing {agreeing}");
        assert_eq!(row(&listed, name)["pickable"], true);
    }
}

/// A show not added yet has no orders stored: its list asks by the orders its source gives.
///
/// Mutation: `ask_trackers` passing `gather` no orders asks `S03E07` alone.
#[tokio::test]
async fn a_list_before_the_show_is_added_asks_another_orders_number() {
    let lib = searched(copper_street(false, false), season(1), &[]).await;
    let estate = estate_kings();
    let ids = json!(estate.ids);
    lib.source.0.lock().unwrap().titles.push(estate);
    let name = "Estate.Kings.S01E07.720p.WEB-DL-GRP";
    lib.tracker.find(vec![release(name)]);
    let at = json!({"kind": "show", "ids": ids, "profile_id": "hd", "season": 3, "episode": 7});
    let (listed, asked) = list_asking(&lib, at).await;
    assert_eq!(asked, ["S03E07", "S01E07"]);
    assert_eq!(row(&listed, name)["pickable"], true);
}

/// On a search by tag, the season's list finds the pack of [`a_magnet_let_through_waits_for_a_pick`]
/// as `S01`: Unsure, and a pick from it places the pack under aired S3's numbers.
#[tokio::test]
async fn a_seasons_list_offers_a_magnet_let_through_to_pick() {
    let name = "Estate.Kings.S01.720p.WEB-DL-GRP";
    let pack = Pack::new(name, 1..=10, false);
    let mut lib = searched_packs(estate_kings(), season(3), vec![pack], false).await;
    assert!(lib.added().is_empty(), "{:?}", lib.added());
    let at = json!({"title_id": lib.title, "season": 3});
    let (listed, asked) = list_asking(&lib, at).await;
    assert_eq!(asked, ["S03", "S01"]);
    let found = row(&listed, name);
    assert_eq!(found["ruled_out"], "Unsure", "{found:#}");
    assert_eq!(found["pickable"], true, "{found:#}");

    let input = json!({"title_id": lib.title, "release_name": name});
    lib.call("want_search", input).await.unwrap();
    lib.settle().await;
    assert_eq!(lib.placed().await, placed_season(3, 1..=10, name));
}

/// A Want of aired S1 and S3, which nothing is found for. Then aired S3's list finds the
/// `S01` pack as `alternate`'s S1, and a person picks it. The pick reads the pack for aired
/// S3 alone: missing aired S1 is not picked, and no Job asks for it.
#[tokio::test]
async fn a_pick_from_a_seasons_list_reads_a_pack_for_that_season() {
    let selection = Selection::Chosen {
        seasons: [1, 3].into_iter().collect(),
        parts: std::iter::empty::<PartNumber>().collect(),
        seasonless: false,
    };
    let name = "Estate.Kings.S01.720p.WEB-DL-GRP";
    let pack = Pack::new(name, 1..=10, true);
    let (lib, found, picked) = listed_then_picked(estate_kings(), selection, pack, 3, false).await;
    assert_eq!(found["pickable"], true, "{found:#}");
    let picked = picked.unwrap();
    assert_eq!(lib.placed().await, placed_season(3, 1..=10, name));
    assert_eq!(states(&lib, 1).await, ["missing"; 4], "{picked:#}");
}

/// A Want of aired S2 and S3. Aired S2's list, on a search that drops the tag, finds the `S01`
/// pack. Neither aired S1 nor `alternate`'s S1, aired S3, holds an aired S2 episode: the row is
/// not pickable, the pick is refused, and missing aired S3 is not picked.
///
/// Mutation: `pick::judge` and `pick_parts` both reading the pack against every missing Part:
/// the row is pickable and the pick takes aired S3. Either one alone is caught by the other.
#[tokio::test]
async fn a_pack_whose_other_season_holds_none_of_a_lists_episodes_cannot_be_picked_there() {
    let selection = Selection::Chosen {
        seasons: [2, 3].into_iter().collect(),
        parts: std::iter::empty::<PartNumber>().collect(),
        seasonless: false,
    };
    let name = "Estate.Kings.S01.720p.WEB-DL-GRP";
    let pack = Pack::new(name, 1..=10, true);
    let (lib, found, picked) = listed_then_picked(estate_kings(), selection, pack, 2, true).await;
    assert_eq!(found["pickable"], false, "{found:#}");
    let refused = picked.unwrap_err();
    assert!(refused.message.contains("holds none"), "{refused:?}");
    assert!(lib.added().is_empty(), "{:?}", lib.added());
    assert_eq!(states(&lib, 3).await, ["missing"; 10]);
}

/// A Want of `selection` of `metadata`, searched once with nothing on offer. Then the Tracker
/// offers `pack` as a torrent file, `season`'s list finds it, and a person picks it from
/// there. The list's row for it, and the pick's answer. `loose` as on [`TagSearch`].
async fn listed_then_picked(
    metadata: TitleMetadata,
    selection: Selection,
    pack: Pack,
    season: u32,
    loose: bool,
) -> (Lib, Value, Result<Value, OperationError>) {
    let mut lib = searched_packs(metadata, selection, Vec::new(), loose).await;
    let file = torrent(pack.name, &pack.videos);
    (lib.tracker.torrents.lock().unwrap()).insert(pack.name.to_owned(), file);
    lib.tracker.find(vec![release(pack.name)]);
    lib.videos.insert(pack.name.to_owned(), pack.videos);
    let at = json!({"title_id": lib.title, "season": season});
    let listed = lib.call("release_list", at).await.unwrap();
    let found = row(&listed, pack.name).clone();
    let input = json!({"title_id": lib.title, "release_name": pack.name});
    let picked = lib.call("want_search", input).await;
    lib.settle().await;
    (lib, found, picked)
}

/// A Want of aired S3 and of aired S1 but its E04, which reads skipped. Aired S3's list finds
/// the `S01` pack as `alternate`'s S1. The row is judged for aired S3, as the pick reads it:
/// pickable and not ruled out. The pick places it under aired S3, and aired S1 is untouched.
///
/// Mutation: `pick::judge` reading a pack against every missing Part: the row reads `Other
/// episodes`, for skipped aired S1E04.
#[tokio::test]
async fn a_seasons_list_judges_a_pack_for_that_season() {
    let selection = Selection::Chosen {
        seasons: [3].into_iter().collect(),
        parts: (1..=3)
            .map(|number| PartNumber { season: 1, number })
            .collect(),
        seasonless: false,
    };
    let name = "Estate.Kings.S01.720p.WEB-DL-GRP";
    let pack = Pack::new(name, 1..=10, true);
    let (lib, found, picked) = listed_then_picked(estate_kings(), selection, pack, 3, false).await;
    assert_eq!(found["ruled_out"], Value::Null, "{found:#}");
    assert_eq!(found["pickable"], true, "{found:#}");
    let picked = picked.unwrap();
    assert_eq!(lib.placed().await, placed_season(3, 1..=10, name));
    let s1 = ["missing", "missing", "missing", "skipped"];
    assert_eq!(states(&lib, 1).await, s1, "{picked:#}");
}

/// The same Want, on aired S1's list, finds an `S01` pack of aired S1's four files. The row
/// and the pick read it as aired S1, as before: the pick places those four, aired S3 is left.
#[tokio::test]
async fn a_seasons_list_judges_an_aired_pack_as_before() {
    let selection = Selection::Chosen {
        seasons: [1, 3].into_iter().collect(),
        parts: std::iter::empty::<PartNumber>().collect(),
        seasonless: false,
    };
    let name = "Estate.Kings.S01.720p.WEB-DL-GRP";
    let pack = Pack::new(name, 1..=4, true);
    let (lib, found, picked) = listed_then_picked(estate_kings(), selection, pack, 1, false).await;
    assert_eq!(found["ruled_out"], Value::Null, "{found:#}");
    assert_eq!(found["pickable"], true, "{found:#}");
    let picked = picked.unwrap();
    assert_eq!(lib.placed().await, placed_season(1, 1..=4, name));
    assert_eq!(states(&lib, 3).await, ["missing"; 10], "{picked:#}");
}

/// Estate Kings whose `alternate` calls aired S3 its S5, a number no aired season has. Aired
/// S3's list finds the `S05` pack, and the row and the pick read it as Decide does.
///
/// Mutation: `pick_parts` reading such a pack as `NoPart`: the pick fails.
#[tokio::test]
async fn a_seasons_list_reads_a_pack_no_aired_season_has_as_decide_does() {
    let name = "Estate.Kings.S05.720p.WEB-DL-GRP";
    let pack = Pack::new(name, 1..=10, true);
    let (lib, found, picked) =
        listed_then_picked(estate_kings_with_s5(), season(3), pack, 3, false).await;
    assert_eq!(found["ruled_out"], Value::Null, "{found:#}");
    assert_eq!(found["pickable"], true, "{found:#}");
    let picked = picked.unwrap();
    assert_eq!(
        lib.placed().await,
        placed_season(3, 1..=10, name),
        "{picked:#}"
    );
}
