//! BEHAVIORS.md 4.13 and 4.16 to 4.23, a Release's numbers read in every Episode order:
//! the aired reading stands unless evidence rules it out. 4.15 and 4.31 to 4.49, a
//! season pack's file list. The shows are made up.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use crate::common;

use std::cell::OnceCell;
use std::collections::HashMap;
use std::ops::Deref;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{ProfileId, TitleId};
use bowerbird_core::plugin::{
    ClientDownloadId, DownloadFile, EpisodeOrder, EpisodeOrderName, IndexerProtocol,
    OrderedEpisode, PartMetadata, ReleaseDates, SearchQuery, ShowStatus, TitleMetadata,
    TorrentFile,
};
use bowerbird_core::{ExternalIds, Kind, OperationError, Registry, Release, Scope, Selection};
use bowerbird_titles::want::{self, NewWant};
use common::{Answering, ChangingSource, Rig, WEEK, World, levels};
use futures::FutureExt as _;
use serde_json::{Value, json};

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
        ids: ExternalIds {
            tmdb_id: Some(970_000 + u64::from(name.len() as u32)),
            ..ExternalIds::default()
        },
        parts,
        orders,
        ..TitleMetadata::new(Kind::Show, name, Some(2019))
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

/// Copper Street: one season of 4. `dvd` swaps E03 and E04, or, `agreeing`, numbers them as
/// aired. `orders` false: the source gives none.
fn copper_street(orders: bool, agreeing: bool) -> TitleMetadata {
    let episodes: Vec<Episode> = (1..=4)
        .map(|n| (1, n, "2024-02-05", 500 + u64::from(n), None))
        .collect();
    let swapped = |n: u32| match (agreeing, n) {
        (false, 3) => 4,
        (false, 4) => 3,
        _ => n,
    };
    let dvd: Vec<(u32, u32, u64)> = (1..=4)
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

/// Estate Kings whose `alternate` calls aired S3 its S5, a number no aired season has.
fn estate_kings_with_s5() -> TitleMetadata {
    let mut metadata = estate_kings();
    for episode in &mut metadata.orders[0].episodes {
        episode.season = 5;
    }
    metadata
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

/// Parcel Planet: aired S6 of 10 from 2015, then S7 of 4. `alternate` S6 holds 6 cut films in
/// no aired season, and its S7 is aired S7. With `airing`, aired S6 is the last season of a
/// running show, and `alternate` S7 is its last 4.
fn parcel_planet(airing: bool) -> TitleMetadata {
    let mut episodes: Vec<Episode> = Vec::new();
    for number in 1..=10 {
        episodes.push((6, number, "2015-01-05", 600 + u64::from(number), None));
    }
    let mut alternate: Vec<(u32, u32, u64)> =
        (1..=6).map(|n| (6, n, 9000 + u64::from(n))).collect();
    if airing {
        alternate.extend((1..=4).map(|n| (7, n, 606 + u64::from(n))));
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

/// What a test's Want takes: whole seasons, or `only` these episodes, the rest left out.
struct Asks {
    selection: Selection,
    only: Vec<(u32, u32)>,
}

impl From<Selection> for Asks {
    fn from(selection: Selection) -> Self {
        Self {
            selection,
            only: Vec::new(),
        }
    }
}

fn episode(season: u32, number: u32) -> Asks {
    Asks {
        selection: seasons([season]),
        only: vec![(season, number)],
    }
}

fn seasons(seasons: impl IntoIterator<Item = u32>) -> Selection {
    Selection::Chosen {
        seasons: seasons.into_iter().collect(),
        seasonless: false,
    }
}

/// A site's search by episode tag over `feed`'s Releases: `S03E07` finds the names with that
/// word, `S03` those with a word `S03` or `S03E..`. While `loose`, as a full-text search that
/// drops the tag, it finds them all.
fn tag_search(feed: &Arc<FakeFeed>, loose: &Arc<AtomicBool>) -> Arc<Answering> {
    let (searched, loose) = (Arc::clone(feed), Arc::clone(loose));
    Answering::over(Arc::clone(feed), move |query| {
        let (feed, query) = (Arc::clone(&searched), query.clone());
        let loose = loose.load(Ordering::SeqCst);
        async move {
            let mut found = feed.search(&query).await?;
            let tag = tag(&query);
            let tagged = |word: &str| {
                let word = word.to_ascii_uppercase();
                word == tag || (word.starts_with(&tag) && word[tag.len()..].starts_with('E'))
            };
            found.retain(|release| {
                loose || (release.name.split(|c: char| !c.is_ascii_alphanumeric())).any(tagged)
            });
            Ok(found)
        }
        .boxed()
    })
}

/// `S03E07`, `S03`, or nothing for a search by name alone.
fn tag(query: &SearchQuery) -> String {
    match (query.season, query.number) {
        (Some(season), Some(number)) => format!("S{season:02}E{number:02}"),
        (Some(season), None) => format!("S{season:02}"),
        _ => String::new(),
    }
}

struct Lib {
    rig: Rig,
    /// Made once, when first asked: each costs as much as a round of the worker.
    registry: OnceCell<Registry>,
    source: Arc<ChangingSource>,
    tracker: Arc<FakeFeed>,
    /// As on [`tag_search`].
    loose: Arc<AtomicBool>,
    title: TitleId,
    now: i64,
    completed: usize,
    /// Downloads added stay running.
    held: bool,
    /// A pack's videos by its Release name.
    videos: HashMap<String, Vec<String>>,
}

impl Deref for Lib {
    type Target = Rig;

    fn deref(&self) -> &Rig {
        &self.rig
    }
}

impl Lib {
    /// A Want for every episode of `metadata`, specials too, matched and searched once. The
    /// Tracker has a Feed, and every search finds all of `found` and `packs`.
    async fn new(metadata: TitleMetadata, found: Vec<Release>, packs: Vec<Pack>) -> Self {
        let mut lib = Self::built(metadata, Selection::All.into(), true, found, packs).await;
        lib.start().await;
        lib
    }

    /// A Want of `asks`, searched once by [`tag_search`]. No Feed.
    async fn tagged(
        metadata: TitleMetadata,
        asks: impl Into<Asks>,
        found: Vec<Release>,
        packs: Vec<Pack>,
    ) -> Self {
        let mut lib = Self::built(metadata, asks.into(), false, found, packs).await;
        lib.start().await;
        lib
    }

    /// [`Lib::tagged`] on a search that drops the tag.
    async fn loose(
        metadata: TitleMetadata,
        asks: impl Into<Asks>,
        found: Vec<Release>,
        packs: Vec<Pack>,
    ) -> Self {
        let mut lib = Self::built(metadata, asks.into(), false, found, packs).await;
        lib.loose.store(true, Ordering::SeqCst);
        lib.start().await;
        lib
    }

    /// The Want, not matched yet and not searched.
    async fn built(
        metadata: TitleMetadata,
        asks: Asks,
        has_feed: bool,
        found: Vec<Release>,
        packs: Vec<Pack>,
    ) -> Self {
        let tracker = FakeFeed::new(has_feed);
        let loose = Arc::new(AtomicBool::new(false));
        let search: Arc<dyn IndexerProtocol> = if has_feed {
            tracker.clone()
        } else {
            tag_search(&tracker, &loose)
        };
        let source = Arc::new(ChangingSource::default());
        source.set(metadata.clone());
        let world = World::with_media_paths(|dir| vec![("shows", dir.join("shows"))]);
        let rig = Rig::with(world, json!({ "hd": levels(&["720p"]) }), |plugins| {
            plugins.metadata_source = source.clone();
            plugins.indexers = common::indexers(vec![("tracker", search)]);
        });
        let input = NewWant {
            kind: Kind::Show,
            name: metadata.name.clone(),
            year: Some(2019),
            ids: ExternalIds::default(),
            scope: Scope {
                selection: asks.selection,
                future: true,
                specials: true,
            },
            profile_id: ProfileId::new("hd"),
        };
        let bus = rig.bus.clone();
        let want = (rig.store)
            .call(move |c| want::add(c, &bus, input, "local"))
            .await
            .unwrap();
        if !asks.only.is_empty() {
            rig.match_keeping(&want.id, metadata, &asks.only).await;
        }
        let mut lib = Self {
            registry: OnceCell::new(),
            rig,
            source,
            tracker,
            loose,
            title: want.title.id,
            now: common::now(),
            completed: 0,
            held: false,
            videos: HashMap::new(),
        };
        lib.offer(found, packs);
        lib
    }

    /// The Tracker finds `found` and `packs`, and nothing it found before.
    fn offer(&mut self, mut found: Vec<Release>, packs: Vec<Pack>) {
        for pack in packs {
            if pack.torrent {
                let file = torrent(pack.name, &pack.videos);
                (self.tracker.torrents.lock().unwrap()).insert(pack.name.to_owned(), file);
            }
            if found.iter().all(|release| release.name != pack.name) {
                found.push(release(pack.name));
            }
            self.videos.insert(pack.name.to_owned(), pack.videos);
        }
        self.tracker.find(found);
    }

    async fn start(&mut self) {
        self.engine.pace_at(self.now).await;
        self.settle().await;
    }

    /// Runs every Job that can run, each Download completing, until nothing new is added.
    async fn settle(&mut self) {
        loop {
            for _ in 0..4 {
                self.now += 2;
                self.pace(self.now).await;
            }
            let before = self.completed;
            self.complete_added();
            if self.completed == before {
                break;
            }
            for _ in 0..3 {
                self.engine.tick_at(self.now).await.unwrap();
            }
        }
    }

    /// The Feed brings `name`, published at `published_at`.
    async fn publish(&mut self, name: &str, published_at: Option<&str>) {
        self.tracker.publish([published(name, published_at)]);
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
        let added = self.taken();
        for (index, release) in added.iter().enumerate().skip(self.completed) {
            let videos = (self.videos.get(release).cloned()).unwrap_or_else(|| files(release));
            let files = (videos.iter())
                .map(|video| DownloadFile {
                    path: self.path(format!("downloads/{release}/{video}.mkv")),
                    bytes: video.len() as u64,
                })
                .collect();
            let id = ClientDownloadId::new(format!("fake-{}", index + 1));
            self.client.complete(&id, files);
        }
        self.completed = added.len();
    }

    /// Each live file as `S03E03 <- <release name>`, by the Part it is placed for.
    async fn placed(&self) -> Vec<String> {
        self.store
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

    /// A video is placed at `path`, under the Media path.
    async fn has_path(&self, path: &str) -> bool {
        self.live().await.contains(&format!("shows:{path}"))
    }

    fn registry(&self) -> &Registry {
        self.registry.get_or_init(|| self.rig.registry())
    }

    async fn call(&self, name: &str, input: Value) -> Value {
        common::call(self.registry(), name, input).await
    }

    /// Every Job step about `name`.
    async fn steps(&self, name: &str) -> Vec<Value> {
        let jobs = self.call("job_list", json!({})).await;
        let mut steps = Vec::new();
        for job in jobs["items"].as_array().unwrap() {
            let got = self.call("job_get", json!({"job_id": job["id"]})).await;
            let about = got["steps"].as_array().unwrap().iter();
            steps.extend(about.filter(|step| step["release_name"] == name).cloned());
        }
        steps
    }

    /// Fails unless a Job step about `name` gives `reason`.
    async fn says(&self, name: &str, reason: &str, what: &str) {
        let steps = self.steps(name).await;
        let reasons: Vec<_> = steps.iter().map(|step| &step["reason"]).collect();
        assert!(reasons.contains(&&json!(reason)), "{what}: {reasons:?}");
    }

    /// `title_list_releases` for `at`, and the tags it asked the Tracker.
    async fn list(&self, at: Value) -> (Value, Vec<String>) {
        let before = self.asked().len();
        let listed = self.call("title_list_releases", at).await;
        (listed, self.asked().split_off(before))
    }

    /// The episode's list's row for `name`.
    async fn listed(&self, season: u32, episode: u32, name: &str) -> Value {
        let at = json!({"title_id": self.title, "season": season, "episode": episode});
        row(&self.list(at).await.0, name).clone()
    }

    /// A person picks `name` for the show; the rounds after.
    async fn pick(&mut self, name: &str) -> Result<Value, OperationError> {
        let input = json!({"title_id": self.title, "release_name": name});
        let picked = common::try_call(self.registry(), "title_set_pick", input).await;
        self.settle().await;
        picked
    }

    /// Each search's [`tag`].
    fn asked(&self) -> Vec<String> {
        self.tracker.queries().iter().map(tag).collect()
    }

    /// Each episode's state in `season`, by number.
    async fn states(&self, season: u32) -> Vec<String> {
        let input = json!({"title_id": self.title, "seasons": [season]});
        let title = self.call("title_read", input).await;
        (title["seasons"][0]["parts"].as_array().unwrap().iter())
            .map(|part| part["state"].as_str().unwrap().to_owned())
            .collect()
    }

    /// Every Tracker and download client call: searches, links fetched, adds and client reads.
    fn calls(&self) -> [usize; 6] {
        [
            self.tracker.searches(),
            self.tracker.fetched.lock().unwrap().len(),
            self.client.added().len(),
            self.client.downloads_calls(),
            self.client.list_calls(),
            self.client.files_calls(),
        ]
    }
}

fn release(name: &str) -> Release {
    Release {
        // Their torrents' files are of any size.
        bytes: None,
        ..common::release_from("tracker", name)
    }
}

fn published(name: &str, at: Option<&str>) -> Release {
    Release {
        published_at: at.map(str::to_owned),
        ..release(name)
    }
}

/// The videos a Download of `release` holds: a double episode's in two files.
fn files(release: &str) -> Vec<String> {
    match release.split_once("S01E03E04") {
        Some((show, tags)) => vec![format!("{show}S01E03{tags}"), format!("{show}S01E04{tags}")],
        None => vec![release.to_owned()],
    }
}

/// `listed`'s row for `name`.
fn row<'a>(listed: &'a Value, name: &str) -> &'a Value {
    (listed["releases"].as_array().unwrap().iter())
        .find(|row| row["name"] == name)
        .unwrap_or_else(|| panic!("{name} not listed: {listed:#}"))
}

/// Fails unless the list's `row` reads `ruled_out` and `pickable`.
fn reads(row: &Value, ruled_out: impl Into<Value>, pickable: bool, what: &str) {
    let read = (&row["ruled_out"], &row["pickable"]);
    let expected = (&ruled_out.into(), &json!(pickable));
    assert_eq!(read, expected, "{what}: {row:#}");
}

/// `S06E01 <- name` for each of `numbers`.
fn placed_season(season: u32, numbers: impl IntoIterator<Item = u32>, name: &str) -> Vec<String> {
    (numbers.into_iter())
        .map(|n| format!("S{season:02}E{n:02} <- {name}"))
        .collect()
}

/// The three ways Copper Street's orders can stand, by name.
const COPPER_ORDERS: [(&str, bool, bool); 3] = [
    ("no orders", false, false),
    ("orders that agree", true, true),
    ("a disc order that differs", true, false),
];

const ESTATE_S01: &str = "Estate.Kings.S01.720p.WEB-DL-GRP";
const ESTATE_S01E07: &str = "Estate.Kings.S01E07.720p.WEB-DL-GRP";
const ESTATE_S03E07_PATH: &str =
    "Estate Kings (2019)/Season 03/Estate Kings - S03E07 [WEBDL-720p].mkv";
const PARCEL_S06: &str = "Parcel.Planet.S06.720p.WEB-DL-GRP";
const PARCEL_UNSURE: &str = "unsure: S06E01 to S06E06 or alternate S06E01 to alternate S06E06";

/// Singles numbered as aired S1, by what points at an episode: their date, or their number
/// alone. `release_explain` given the Title reads a name by its `published_at` as Decide does.
#[tokio::test]
async fn a_single_is_the_episode_its_date_or_its_number_alone_points_at() {
    let mut lib = Lib::new(estate_kings(), Vec::new(), Vec::new()).await;
    let old = "Estate.Kings.S01E03.720p.WEB-DL-OLD";
    lib.publish(old, Some("2019-01-08T09:00:00Z")).await;
    let mut placed = vec![format!("S01E03 <- {old}")];
    assert_eq!(lib.placed().await, placed, "as aired S1E03 aired");

    // By the drop day it is aired S03E03, which holds nothing to compare; with no date it is
    // aired S01E03, held.
    let fresh = "Estate.Kings.S01E03.720p.WEB-DL-GRP";
    let drop_day = "2025-03-01T09:00:00Z";
    for (published_at, upgrades) in [(Some(drop_day), Value::Null), (None, json!("S01E03"))] {
        let input = json!({
            "profile_id": "hd", "title_id": lib.title,
            "releases": [{ "name": fresh, "published_at": published_at }],
        });
        let explained = lib.call("release_explain", input).await;
        let parts = &explained["releases"][0]["upgrade"]["parts"];
        assert_eq!(parts, &upgrades, "explained, published {published_at:?}");
    }
    lib.publish(fresh, Some(drop_day)).await;
    placed.push(format!("S03E03 <- {fresh}"));
    assert_eq!(lib.placed().await, placed, "fresh");
    let path = "Estate Kings (2019)/Season 03/Estate Kings - S03E03 [WEBDL-720p].mkv";
    assert!(
        lib.has_path(path).await,
        "fresh: named by the aired numbers"
    );

    // Published long after both readings aired, which says nothing: the aired one stands.
    let late = "Estate.Kings.S01E02.720p.WEB-DL-GRP";
    lib.publish(late, Some("2025-09-01T09:00:00Z")).await;
    placed.insert(0, format!("S01E02 <- {late}"));
    assert_eq!(lib.placed().await, placed, "late");

    // No aired S1E07; streaming numbering's S1E07 is aired S3E07 alone: Lone.
    lib.publish(ESTATE_S01E07, None).await;
    placed.push(format!("S03E07 <- {ESTATE_S01E07}"));
    assert_eq!(lib.placed().await, placed, "lone");
}

/// The episode's name in the Release, or the drop day, names aired S3 with nothing held.
#[tokio::test]
async fn a_name_in_the_release_or_a_fresh_double_places_each_file_by_its_reading() {
    for (name, published, episodes) in [
        (
            "Estate.Kings.S01E03.Open.House.720p.WEB-DL-GRP",
            "2025-09-01T09:00:00Z",
            3..=3,
        ),
        (
            "Estate.Kings.S01E03E04.720p.WEB-DL-GRP",
            "2025-03-01T09:00:00Z",
            3..=4,
        ),
    ] {
        let mut lib = Lib::new(estate_kings(), Vec::new(), Vec::new()).await;
        lib.publish(name, Some(published)).await;
        assert_eq!(lib.placed().await, placed_season(3, episodes, name));
    }
}

/// Room Nine's searches find three names no reading settles, and none is added. Then a hand
/// pick settles one, and the Feed brings S3E01 a week before aired S3E01 aired.
#[tokio::test]
async fn what_no_reading_settles_is_left_until_a_hand_pick() {
    // `dvd`'s S4E1 is the special S0E2 alone, and a special is never taken on a Lone reading.
    let special = "Room.Nine.S04E01.720p.WEB-DL-GRP";
    // `alternate`'s S7E1 is a cut film in no aired season.
    let cut_film = "Room.Nine.S07E01.720p.WEB-DL-GRP";
    // Aired S3 has 5, `dvd`'s S3 has 6 and starts with the special: the fit would place the
    // special inside a season, so the pack is held whole.
    let pack = "Room.Nine.S03.720p.WEB-DL-GRP";
    let mut lib = Lib::new(
        room_nine(),
        vec![release(special), release(cut_film)],
        vec![Pack::new(pack, 1..=6, true)],
    )
    .await;
    assert_eq!(lib.taken(), [""; 0], "searched");
    let row = lib.listed(1, 1, cut_film).await;
    reads(&row, "Other episodes", false, "a cut film");
    lib.says(pack, "unsure: S00E01 to S03E05", "a pack with a special")
        .await;
    lib.says(special, "unsure: S00E02", "a lone special").await;
    let row = lib.listed(0, 2, special).await;
    reads(&row, "Unsure", true, "a lone special");

    lib.pick(special).await.unwrap();
    let mut placed = vec![format!("S00E02 <- {special}")];
    assert_eq!(lib.placed().await, placed, "the special picked");

    // The time rule points at the special, the title in the name at aired S3E01.
    let named = "Room.Nine.S03E01.The.Locked.Door.720p.WEB-DL-GRP";
    let day_after_the_special = Some("2025-02-21T09:00:00Z");
    lib.publish(named, day_after_the_special).await;
    assert_eq!(lib.taken(), [special], "evidence that disagrees");
    lib.offer(vec![published(named, day_after_the_special)], Vec::new());
    let row = lib.listed(0, 1, named).await;
    reads(&row, "Unsure", true, "evidence that disagrees");

    // The time rule rules out aired S3E01, and the special is the one reading out by then.
    let name = "Room.Nine.S03E01.720p.WEB-DL-GRP";
    lib.publish(name, day_after_the_special).await;
    placed.insert(0, format!("S00E01 <- {name}"));
    assert_eq!(lib.placed().await, placed, "the date alone");
}

/// Out ten days before its aired episode, and before the disc reading's aired too: no reading
/// had aired, so nothing is taken. The aired episode's list offers it to pick, and the two
/// episodes it could be, no other, read Unsure beside Missing. With no orders it would be
/// taken as S01E04. Then last week's episode comes a day after this week's aired.
#[tokio::test]
async fn an_early_copy_is_unsure_and_a_late_one_is_its_aired_episode() {
    let early = "Harbor.Lights.S01E04.720p.WEB-DL-GRP";
    let found = Release {
        bytes: Some(900_000_000),
        ..published(early, Some("2025-05-16T09:00:00Z"))
    };
    let mut lib = Lib::new(harbor_lights(), vec![found], Vec::new()).await;
    assert_eq!(lib.taken(), [""; 0], "early");
    lib.says(early, "unsure: S01E04 or S01E03", "early").await;
    reads(&lib.listed(1, 4, early).await, "Unsure", true, "early");
    // One file, not two: its judged step counts no second Part and its whole size.
    let mut steps = lib.steps(early).await;
    steps.retain(|step| step["detail"]["name"] == "judged");
    assert!(!steps.is_empty(), "early: judged");
    for step in steps {
        let detail = &step["detail"];
        assert!(detail["parts"] == 0 || detail["parts"] == 1, "{step:#}");
        assert_eq!(detail["size"], 900_000_000, "{step:#}");
    }
    let input = json!({"title_id": lib.title, "seasons": [1]});
    let title = lib.call("title_read", input).await;
    let parts = title["seasons"][0]["parts"].as_array().unwrap();
    let unsure: Vec<_> = (parts.iter())
        .filter(|part| part["unsure"] == true)
        .map(|part| (part["number"].as_u64().unwrap(), &part["state"]))
        .collect();
    let missing = &json!("missing");
    assert_eq!(unsure, [(3, missing), (4, missing)], "early: {title:#}");

    // Fresh points at the disc reading, but the aired episode aired too lately for that to
    // mean anything.
    let late = "Harbor.Lights.S01E03.720p.WEB-DL-GRP";
    lib.publish(late, Some("2025-05-27T09:00:00Z")).await;
    assert_eq!(lib.placed().await, [format!("S01E03 <- {late}")], "late");
}

/// The measured common case: Releases that follow the aired order. A disc order that differs
/// takes every single, and the pack by torrent file or magnet, as a show with no orders or
/// orders that agree does, with the same Tracker and download client calls.
#[tokio::test]
async fn a_disc_order_that_differs_takes_every_release_as_before() {
    let pack = "Copper.Street.S01.720p.WEB-DL-GRP";
    let single = |n| format!("Copper.Street.S01E{n:02}.720p.WEB-DL-GRP");
    let singles: Vec<Release> = (1..=4).map(|n| release(&single(n))).collect();
    let singles_placed = (1..=4)
        .map(|n| format!("S01E{n:02} <- {}", single(n)))
        .collect();
    for (what, found, torrent, expected) in [
        ("singles", singles, None, singles_placed),
        ("torrent", vec![], Some(true), placed_season(1, 1..=4, pack)),
        ("magnet", vec![], Some(false), placed_season(1, 1..=4, pack)),
    ] {
        let mut calls = Vec::new();
        for (orders, given, agreeing) in COPPER_ORDERS {
            let packs = torrent.map(|torrent| Pack::new(pack, 1..=4, torrent));
            let metadata = copper_street(given, agreeing);
            let lib = Lib::new(metadata, found.clone(), packs.into_iter().collect()).await;
            assert_eq!(lib.placed().await, expected, "{what}, {orders}");
            calls.push(lib.calls());
            assert_eq!(calls.last(), calls.first(), "{what}, {orders}");
        }
    }
}

/// The common case by tag: each of the three searches one episode once and takes it, and lists
/// another by one call.
#[tokio::test]
async fn a_show_whose_releases_follow_the_aired_order_is_asked_once() {
    let single = |n| format!("Copper.Street.S01E{n:02}.720p.WEB-DL-GRP");
    for (orders, given, agreeing) in COPPER_ORDERS {
        let found = (1..=4).map(|n| release(&single(n))).collect();
        let metadata = copper_street(given, agreeing);
        let lib = Lib::tagged(metadata, episode(1, 3), found, Vec::new()).await;
        assert_eq!(lib.asked(), ["S01E03"], "{orders}: searched");
        let placed = [format!("S01E03 <- {}", single(3))];
        assert_eq!(lib.placed().await, placed, "{orders}");

        let at = json!({"title_id": lib.title, "season": 1, "episode": 4});
        let (listed, asked) = lib.list(at).await;
        assert_eq!(asked, ["S01E04"], "{orders}: listed");
        let pickable = &row(&listed, &single(4))["pickable"];
        assert_eq!(pickable, true, "{orders}: {listed:#}");
    }
}

/// What is asked with nothing on offer.
#[tokio::test]
async fn a_season_is_asked_by_each_season_another_order_gives_it() {
    let year_season: Vec<Episode> = (1..=2)
        .map(|n| (1933, n, "1933-04-03", 900 + u64::from(n), None))
        .collect();
    let year_orders = vec![
        order(EpisodeOrderName::Dvd, &[(1933, 2, 901), (1933, 1, 902)]),
        order(EpisodeOrderName::Alternate, &[(5, 1, 901), (5, 2, 902)]),
    ];
    let cases: [(&str, TitleMetadata, Asks, &[&str]); 3] = [
        (
            "a season its orders keep whole",
            copper_street(true, false),
            seasons([1]).into(),
            &["S01"],
        ),
        // Its `dvd` season is its aired one: only `alternate`'s S2 is asked after.
        (
            "a season another order numbers",
            lantern_row(),
            seasons([1]).into(),
            &["S01", "S02"],
        ),
        // Asked as its season, then by each other order's number. `dvd` keeps the year
        // season, so it adds no `S1933E02`.
        (
            "an episode of a season numbered by year",
            show("Merrie Reels", &year_season, year_orders),
            episode(1933, 1),
            &["S1933", "S05E01"],
        ),
    ];
    for (what, metadata, asks, asked) in cases {
        let lib = Lib::tagged(metadata, asks, Vec::new(), Vec::new()).await;
        assert_eq!(lib.asked(), asked, "{what}");
    }
}

/// Three orders, three numbers for one episode: with nothing on offer, each is asked, aired
/// first. Found by the aired query, asked once.
#[tokio::test]
async fn an_episode_three_orders_number_apart_is_asked_three_times_at_most() {
    let lib = Lib::tagged(lantern_row(), episode(1, 1), Vec::new(), Vec::new()).await;
    let mut asked = lib.asked();
    asked.retain(|query| query.contains('E'));
    assert_eq!(asked.len(), 3, "nothing found: {:?}", lib.asked());
    assert_eq!(asked[0], "S01E01", "aired first: {asked:?}");

    let name = "Lantern.Row.S01E01.720p.WEB-DL-GRP";
    let lib = Lib::tagged(
        lantern_row(),
        episode(1, 1),
        vec![release(name)],
        Vec::new(),
    )
    .await;
    assert_eq!(lib.asked(), ["S01E01"], "found by the aired query");
    assert_eq!(lib.placed().await, [format!("S01E01 <- {name}")]);
}

/// Aired S3E07 is streaming numbering's S1E07, which the aired order lacks: the aired query
/// finds nothing, the `alternate` query finds it, and it is placed under the aired numbers.
/// When the aired query's answer already reads as the episode, no other is asked.
#[tokio::test]
async fn an_episode_is_found_by_another_orders_number() {
    let found = || vec![release(ESTATE_S01E07)];
    let by_tag = Lib::tagged(estate_kings(), episode(3, 7), found(), Vec::new()).await;
    let loose = Lib::loose(estate_kings(), episode(3, 7), found(), Vec::new()).await;
    for (what, lib, asked) in [
        ("by tag", by_tag, &["S03E07", "S01E07"][..]),
        ("by the aired query", loose, &["S03E07"]),
    ] {
        assert_eq!(lib.asked(), asked, "{what}");
        let placed = [format!("S03E07 <- {ESTATE_S01E07}")];
        assert_eq!(lib.placed().await, placed, "{what}");
        assert!(lib.has_path(ESTATE_S03E07_PATH).await, "{what}");
    }

    // Judged by the readings: an old `S01E03` is aired S1E03, so the aired S3E03 Want takes
    // nothing on the number alone.
    let name = "Estate.Kings.S01E03.720p.WEB-DL-GRP";
    let old = published(name, Some("2025-09-01T09:00:00Z"));
    let lib = Lib::tagged(estate_kings(), episode(3, 3), vec![old], Vec::new()).await;
    assert_eq!(lib.taken(), [""; 0], "reads as the aired episode");
}

/// An episode's list asks as a search does: aired S3E07 as `S03E07`, then as `alternate`'s
/// `S01E07`, which finds it. A show not added yet has no orders stored: its list asks by the
/// orders its source gives.
#[tokio::test]
async fn an_episodes_list_asks_another_orders_number_after_the_aired_one() {
    let found = vec![release(ESTATE_S01E07)];
    let added = Lib::tagged(estate_kings(), seasons([1]), found.clone(), Vec::new()).await;
    assert_eq!(added.taken(), [""; 0], "aired S1 has no E07");
    let at = json!({"title_id": added.title, "season": 3, "episode": 7});

    let mut other = Lib::tagged(
        copper_street(false, false),
        seasons([1]),
        Vec::new(),
        Vec::new(),
    )
    .await;
    other.source.set(estate_kings());
    other.offer(found, Vec::new());
    let at_source = json!({"kind": "show", "ids": estate_kings().ids, "profile_id": "hd",
        "season": 3, "episode": 7});
    for (what, lib, at) in [("added", added, at), ("not added", other, at_source)] {
        let (listed, asked) = lib.list(at).await;
        assert_eq!(asked, ["S03E07", "S01E07"], "{what}");
        reads(row(&listed, ESTATE_S01E07), Value::Null, true, what);
    }
}

/// Aired S3 is streaming numbering's S1: the season is asked as `S03`, then as `S01`, which
/// finds the pack. Its aired S1 holds none of the Job's episodes, and `alternate`'s S1 holds
/// them all, so Decide lets it through. Its torrent file lists ten files, which aired S1
/// lacks: they are placed under aired S3's numbers.
#[tokio::test]
async fn a_season_is_asked_by_another_orders_season_after_the_aired_one() {
    let pack = Pack::new(ESTATE_S01, 1..=10, true);
    let lib = Lib::tagged(estate_kings(), seasons([3]), Vec::new(), vec![pack]).await;
    assert_eq!(lib.asked(), ["S03", "S01"]);
    assert_eq!(lib.placed().await, placed_season(3, 1..=10, ESTATE_S01));
    assert!(lib.has_path(ESTATE_S03E07_PATH).await);
    // Searches, links fetched, adds, then the client's reads.
    assert_eq!(lib.calls()[..3], [2, 1, 1]);
}

/// The same name let through, but its files do not rule the aired reading out: they are aired
/// S1's own, or carry no episode number. Nothing is placed on the name's numbers. One torrent
/// file is fetched and nothing is added, and the Refusal keeps a later search from fetching
/// it again.
#[tokio::test]
async fn a_pack_let_through_whose_files_are_not_the_season_is_refused_once() {
    let extras = Pack {
        name: ESTATE_S01,
        videos: vec!["Estate.Kings.Making.Of.720p.WEB-DL-GRP".to_owned()],
        torrent: true,
    };
    for (pack, refused) in [
        (
            Pack::new(ESTATE_S01, 1..=4, true),
            "its files are S01E01 to S01E04",
        ),
        (extras, "its files name no episode"),
    ] {
        let mut lib = Lib::tagged(estate_kings(), seasons([3]), Vec::new(), vec![pack]).await;
        assert_eq!(lib.taken(), [""; 0], "{refused}");
        assert_eq!(lib.placed().await, [""; 0], "{refused}");
        lib.says(ESTATE_S01, refused, "searched").await;
        assert_eq!(lib.calls()[1], 1, "{refused}: one torrent file fetched");

        lib.call("title_search", json!({"title_id": lib.title}))
            .await;
        lib.settle().await;
        assert_eq!(lib.calls()[1], 1, "{refused}: not fetched again");
        assert_eq!(lib.taken(), [""; 0], "{refused}: searched again");
    }
}

/// A magnet's list is known only once it downloads: the pack is Unsure, nothing is added, and
/// the season's and the episode's lists offer it to pick. A pick downloads it, and its files
/// are placed under aired S3's numbers.
#[tokio::test]
async fn a_magnet_let_through_waits_for_a_pick() {
    let pack = Pack::new(ESTATE_S01, 1..=10, false);
    let mut lib = Lib::tagged(estate_kings(), seasons([3]), Vec::new(), vec![pack]).await;
    assert_eq!(lib.taken(), [""; 0], "searched");
    // An episode's tag finds no season pack.
    lib.loose.store(true, Ordering::SeqCst);
    let row_of_one = lib.listed(3, 1, ESTATE_S01).await;
    reads(&row_of_one, "Unsure", true, "the episode's list");
    lib.loose.store(false, Ordering::SeqCst);
    let at = json!({"title_id": lib.title, "season": 3});
    let (listed, asked) = lib.list(at).await;
    assert_eq!(asked, ["S03", "S01"], "the season's list");
    reads(
        row(&listed, ESTATE_S01),
        "Unsure",
        true,
        "the season's list",
    );

    lib.pick(ESTATE_S01).await.unwrap();
    let placed = placed_season(3, 1..=10, ESTATE_S01);
    assert_eq!(lib.placed().await, placed, "picked");
}

/// A pick by name, with no list, of an `S01` pack nothing was found for before. It is read as
/// Decide reads it: aired S3 when the Want leaves out aired S1, which stays skipped, and as
/// before, with one `S01` search, when the Want covers aired S1.
#[tokio::test]
async fn a_pick_by_name_reads_a_pack_as_decide_does() {
    for (what, wanted, files, asked, placed) in [
        ("aired S3", 3, 10, &["S03", "S01", "S01"][..], true),
        (
            "aired S3, aired S1's files",
            3,
            4,
            &["S03", "S01", "S01"],
            false,
        ),
        ("aired S1", 1, 4, &["S01", "S01"], true),
    ] {
        let mut lib = Lib::tagged(estate_kings(), seasons([wanted]), Vec::new(), Vec::new()).await;
        let pack = Pack::new(ESTATE_S01, 1..=files, true);
        lib.offer(Vec::new(), vec![pack]);
        lib.pick(ESTATE_S01).await.unwrap();
        if placed {
            assert_eq!(lib.asked(), asked, "{what}");
            let placed = placed_season(wanted, 1..=files, ESTATE_S01);
            assert_eq!(lib.placed().await, placed, "{what}");
            assert_eq!(lib.calls()[..3], [asked.len(), 1, 1], "{what}");
        } else {
            assert_eq!(lib.taken(), [""; 0], "{what}");
            lib.says(ESTATE_S01, "its files are S01E01 to S01E04", what)
                .await;
        }
        if wanted == 3 {
            assert_eq!(lib.states(1).await, ["skipped"; 4], "{what}");
        }
    }
}

/// `alternate` calls aired S3 its S5, a number no aired season has. A pick by name with no
/// list is refused before any search. Aired S3's list then finds the pack, and the row and
/// the pick read it as Decide does.
#[tokio::test]
async fn a_pack_no_aired_season_has_is_picked_from_a_list_only() {
    let name = "Estate.Kings.S05.720p.WEB-DL-GRP";
    let mut lib = Lib::tagged(estate_kings_with_s5(), seasons([3]), Vec::new(), Vec::new()).await;
    let searches = lib.calls()[0];
    lib.offer(Vec::new(), vec![Pack::new(name, 1..=10, true)]);
    let refused = lib.pick(name).await.unwrap_err();
    assert!(refused.message.contains("names no season"), "{refused:?}");
    assert_eq!(lib.calls()[..3], [searches, 0, 0], "picked by name");
    assert_eq!(lib.states(3).await, ["missing"; 10], "picked by name");

    let at = json!({"title_id": lib.title, "season": 3});
    let (listed, _) = lib.list(at).await;
    reads(row(&listed, name), Value::Null, true, "listed");
    lib.pick(name).await.unwrap();
    let placed = placed_season(3, 1..=10, name);
    assert_eq!(lib.placed().await, placed, "picked from the list");
}

/// One season's list finds an `S01` pack nothing was found for before, and a person picks it.
/// The row and the pick read the pack for that season alone; the other season is not picked.
#[tokio::test]
async fn a_pick_from_a_seasons_list_reads_a_pack_for_that_season() {
    struct Case {
        what: &'static str,
        wanted: Selection,
        files: u32,
        /// The search drops the tag.
        loose: bool,
        list: u32,
        placed: bool,
        /// Another season, and what each of its episodes stays.
        other: (u32, &'static str, usize),
    }
    for case in [
        Case {
            what: "alternate's S1 on aired S3's list",
            wanted: seasons([1, 3]),
            files: 10,
            loose: false,
            list: 3,
            placed: true,
            other: (1, "missing", 4),
        },
        Case {
            what: "the same, aired S1 left out",
            wanted: seasons([3]),
            files: 10,
            loose: false,
            list: 3,
            placed: true,
            other: (1, "skipped", 4),
        },
        Case {
            what: "aired S1's files on its own list",
            wanted: seasons([1, 3]),
            files: 4,
            loose: false,
            list: 1,
            placed: true,
            other: (3, "missing", 10),
        },
        // Neither aired S1 nor `alternate`'s S1, aired S3, holds an aired S2 episode.
        Case {
            what: "on aired S2's list",
            wanted: seasons([2, 3]),
            files: 10,
            loose: true,
            list: 2,
            placed: false,
            other: (3, "missing", 10),
        },
    ] {
        let what = case.what;
        let nothing = Vec::new;
        let mut lib = if case.loose {
            Lib::loose(estate_kings(), case.wanted, nothing(), Vec::new()).await
        } else {
            Lib::tagged(estate_kings(), case.wanted, nothing(), Vec::new()).await
        };
        let pack = Pack::new(ESTATE_S01, 1..=case.files, true);
        lib.offer(Vec::new(), vec![pack]);
        let at = json!({"title_id": lib.title, "season": case.list});
        let (listed, _) = lib.list(at).await;
        let found = row(&listed, ESTATE_S01);
        assert_eq!(found["pickable"], case.placed, "{what}: {found:#}");
        let picked = lib.pick(ESTATE_S01).await;
        if case.placed {
            assert_eq!(found["ruled_out"], Value::Null, "{what}: {found:#}");
            picked.unwrap();
            let placed = placed_season(case.list, 1..=case.files, ESTATE_S01);
            assert_eq!(lib.placed().await, placed, "{what}");
        } else {
            let refused = picked.unwrap_err();
            assert!(
                refused.message.contains("holds none"),
                "{what}: {refused:?}"
            );
            assert_eq!(lib.taken(), [""; 0], "{what}");
        }
        let (season, state, episodes) = case.other;
        let states = lib.states(season).await;
        assert_eq!(states, vec![state; episodes], "{what}: S{season}");
    }
}

/// `dvd`'s S1 is aired S1, S2 and S3E01 to E02: an aired S2 Want lets the aired S1 pack
/// through. Its four files are aired S1's: the Release is refused, and aired S2's own pack is
/// taken.
#[tokio::test]
async fn a_disc_season_spanning_aired_seasons_costs_one_torrent_file() {
    let aired_two = "Estate.Kings.S02.720p.WEB-DL-GRP";
    // Better seeded: the aired S1 pack is fetched first.
    let found = [(ESTATE_S01, 500), (aired_two, 5)].map(|(name, seeders)| Release {
        seeders: Some(seeders),
        ..release(name)
    });
    let packs = [ESTATE_S01, aired_two].map(|name| Pack::new(name, 1..=4, true));
    let lib = Lib::loose(
        estate_kings_with_dvd(),
        seasons([2]),
        found.into(),
        packs.into(),
    )
    .await;
    assert_eq!(lib.placed().await, placed_season(2, 1..=4, aired_two));
    assert_eq!(lib.taken(), [aired_two]);
    assert_eq!(lib.calls()[1], 2, "one torrent file each");
}

/// Aired S1 has 4 episodes, the pack holds 10: the aired reading is out, and `alternate`'s
/// S1, aired S3, holds every file. The Job moves to aired S3's Parts, and each file is placed
/// under its aired numbers. Aired S1 goes back to missing, and the pack is never added for it
/// again. A magnet's list is read once the Download completes, before anything is placed.
#[tokio::test]
async fn a_pack_whose_files_its_aired_season_lacks_is_the_season_another_order_names() {
    for (what, torrent) in [("torrent", true), ("magnet", false)] {
        let pack = Pack::new(ESTATE_S01, 1..=10, torrent);
        let lib = Lib::new(estate_kings(), Vec::new(), vec![pack]).await;
        let placed = placed_season(3, 1..=10, ESTATE_S01);
        assert_eq!(lib.placed().await, placed, "{what}");
        assert_eq!(lib.taken(), [ESTATE_S01], "{what}: added once");
        lib.says(ESTATE_S01, "its files are S03E01 to S03E10", what)
            .await;
        assert!(lib.has_path(ESTATE_S03E07_PATH).await, "{what}");
    }
}

/// Both `alternate` and `dvd` have a S1 of 10: Unsure, nothing added, and the aired
/// episode's list offers it to pick. A hand pick from aired S1E01's list settles it as
/// the one reading that holds S1E01, `dvd`'s.
#[tokio::test]
async fn a_pack_that_fits_two_other_orders_is_unsure_until_a_pick() {
    let pack = Pack::new(ESTATE_S01, 1..=10, true);
    let mut lib = Lib::new(estate_kings_with_dvd(), Vec::new(), vec![pack]).await;
    assert_eq!(lib.taken(), [""; 0], "searched");
    let unsure = "unsure: S03E01 to S03E10 or S01E01 to S03E02";
    lib.says(ESTATE_S01, unsure, "searched").await;
    reads(
        &lib.listed(1, 1, ESTATE_S01).await,
        "Unsure",
        true,
        "listed",
    );

    lib.pick(ESTATE_S01).await.unwrap();
    let mut expected = placed_season(1, 1..=4, ESTATE_S01);
    expected.extend(placed_season(2, 1..=4, ESTATE_S01));
    expected.extend(placed_season(3, 1..=2, ESTATE_S01));
    assert_eq!(lib.placed().await, expected, "picked");
}

/// 6 files, a whole `alternate` S6 of cut films, and only part of an aired S6 of 10 that
/// finished airing: Unsure, nothing added. S6E8 undated between aired ones is out by 6.10,
/// so its season is finished too.
#[tokio::test]
async fn a_whole_season_of_another_order_inside_a_finished_aired_season_is_unsure() {
    let mut undated = parcel_planet(false);
    (undated.parts.iter_mut())
        .filter(|part| part.season == Some(6) && part.number == Some(8))
        .for_each(|part| part.release_dates = ReleaseDates::default());
    for (what, metadata) in [("dated", parcel_planet(false)), ("E8 undated", undated)] {
        let pack = Pack::new(PARCEL_S06, 1..=6, true);
        let lib = Lib::new(metadata, Vec::new(), vec![pack]).await;
        assert_eq!(lib.taken(), [""; 0], "{what}");
        lib.says(PARCEL_S06, PARCEL_UNSURE, what).await;
    }
}

/// The same 6 files while aired S6 may still be airing: the last season of a running show.
/// Taken as a show with no orders takes it, with the same Tracker and download client calls.
#[tokio::test]
async fn a_half_pack_of_a_season_still_airing_is_taken_as_today() {
    let mut calls = Vec::new();
    for orders in [false, true] {
        let mut metadata = parcel_planet(true);
        if !orders {
            metadata.orders.clear();
        }
        let pack = Pack::new(PARCEL_S06, 1..=6, true);
        let lib = Lib::new(metadata, Vec::new(), vec![pack]).await;
        let placed = placed_season(6, 1..=6, PARCEL_S06);
        assert_eq!(lib.placed().await, placed, "orders {orders}");
        calls.push(lib.calls());
    }
    assert_eq!(calls[1], calls[0]);
}

/// The same pack is added while aired S6 may still be airing, and the show ends during the
/// Download. A torrent file's reading at Fetch stands at completion, and the pack is placed.
/// A magnet's list is first known at completion, read with the season closed: Unsure,
/// and nothing is placed.
#[tokio::test]
async fn a_pack_is_read_with_its_season_as_it_is_when_its_files_are_first_known() {
    for (what, torrent) in [("torrent", true), ("magnet", false)] {
        let pack = Pack::new(PARCEL_S06, 1..=6, torrent);
        let metadata = parcel_planet(true);
        let all = Selection::All.into();
        let mut lib = Lib::built(metadata, all, true, Vec::new(), vec![pack]).await;
        lib.held = true;
        lib.start().await;
        assert_eq!(lib.taken(), [PARCEL_S06], "{what}: before the show ends");
        lib.source.set(TitleMetadata {
            status: Some(ShowStatus::Ended),
            ..parcel_planet(true)
        });
        lib.now += WEEK;
        let refreshed = lib.engine.refresh_titles_since(lib.now).await;
        refreshed.unwrap();
        lib.engine.work_background_at(lib.now).await.unwrap();
        lib.settle().await;
        let title = lib.call("title_read", json!({"title_id": lib.title})).await;
        assert_eq!(title["title"]["status"], "ended", "{what}: refreshed");

        lib.held = false;
        lib.settle().await;
        if torrent {
            let placed = placed_season(6, 1..=6, PARCEL_S06);
            assert_eq!(lib.placed().await, placed, "{what}: completed");
            assert_eq!(lib.taken(), [PARCEL_S06], "{what}: completed");
        } else {
            assert_eq!(lib.placed().await, [""; 0], "{what}: completed");
            lib.says(PARCEL_S06, PARCEL_UNSURE, what).await;
        }
    }
}
