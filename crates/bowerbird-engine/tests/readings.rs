//! BEHAVIORS.md 4.13, a Release's numbers read in every Episode order (#1733): the aired
//! reading stands unless evidence rules it out. Made-up shows from #1518's design, placed by
//! the real Placer into a temp Media path.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]
#![allow(
    clippy::disallowed_methods,
    reason = "tests write their Downloads and read the Media path"
)]

mod common;

use std::sync::Arc;

use bowerbird_core::fake::{FakeFeed, FakeMetadataSource};
use bowerbird_core::id::{ProfileId, TitleId, UserId};
use bowerbird_core::plugin::{
    ClientDownloadId, DownloadFile, EpisodeOrder, EpisodeOrderName, OrderedEpisode, PartMetadata,
    ReleaseDates, TitleMetadata,
};
use bowerbird_core::{
    CallContext, Caller, ExternalIds, Kind, OperationError, Registry, Release, Scope, Selection,
};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_library::OwnFolders;
use bowerbird_placer::FilePlacer;
use bowerbird_rules::Profiles;
use bowerbird_wants::want::{self, NewWant};
use common::World;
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

struct Lib {
    world: World,
    tracker: Arc<FakeFeed>,
    engine: Engine,
    title: TitleId,
    now: i64,
    completed: usize,
}

impl Lib {
    /// A Want for every episode of `metadata`, specials too, matched and searched once.
    async fn new(metadata: TitleMetadata, found: Vec<Release>) -> Self {
        let mut world = World::with_media_paths(|dir| vec![("shows", dir.join("shows"))]);
        let own_folders = OwnFolders::state(world.dir.path())
            .with("engine.workspace_dir", world.path("workspaces"));
        world.library_config = world.library_config.clone().with_own_folders(own_folders);
        let tracker = FakeFeed::new(true);
        tracker.find(found);
        let name = metadata.name.clone();
        let plugins = Plugins {
            metadata_source: Arc::new(FakeMetadataSource {
                titles: vec![metadata],
            }),
            indexers: common::indexers(vec![("tracker", tracker.clone())]),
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
                selection: Selection::All,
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
            tracker,
            engine,
            title: want.title.id,
            now,
            completed: 0,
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
        let added = self.world.client.added();
        for (index, release) in added.iter().enumerate().skip(self.completed) {
            let videos = files(&release.name);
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

    /// `release_list`'s row for `name` among the episode's Releases.
    async fn listed(&self, season: u32, episode: u32, name: &str) -> Value {
        let input = json!({"title_id": self.title, "season": season, "episode": episode});
        let listed = self.call("release_list", input).await.unwrap();
        (listed["releases"].as_array().unwrap().iter())
            .find(|row| row["name"] == name)
            .unwrap_or_else(|| panic!("{name} not listed: {listed:#}"))
            .clone()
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
