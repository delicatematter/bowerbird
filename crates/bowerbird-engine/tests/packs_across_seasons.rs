//! #3044, BEHAVIORS.md 4.5: a pack of several seasons counts once across a show's separate
//! season searches. Each wanted season is its own Job; a pack one Job takes brings the
//! episodes of the others that have not chosen, and those take no second Release.
#![allow(clippy::unwrap_used, reason = "tests")]

mod common;

use std::sync::Arc;

use bowerbird_core::fake::{FakeFeed, FakeMetadataSource};
use bowerbird_core::id::UserId;
use bowerbird_core::plugin::{
    FeedPage, FetchedLink, IndexerProtocol, PageToken, PartMetadata, ReleaseDates, SearchQuery,
    TitleMetadata,
};
use bowerbird_core::{
    CallContext, Caller, ExternalIds, Kind, Mode, OperationError, Release, Title,
};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_rules::Profiles;
use common::{World, now};
use futures::future::BoxFuture;
use serde_json::{Value, json};

const MINUTE: i64 = 60;
const SHOW: u64 = 703_044;
const S01: &str = "Quay.Street.S01.1080p.WEB-DL.DDP5.1.H.264-GRP";
const S01_S02: &str = "Quay.Street.S01-S02.1080p.WEB-DL.DDP5.1.H.264-GRP";
const S02: &str = "Quay.Street.S02.1080p.WEB-DL.DDP5.1.H.264-GRP";
const S03: &str = "Quay.Street.S03.1080p.WEB-DL.DDP5.1.H.264-GRP";

fn profiles() -> Profiles {
    common::profiles(json!({"hd": {
        "levels": [{ "resolution": "1080p" }],
        "choose_after": "0s",
    }}))
}

/// Three seasons of three hour-long episodes, all out.
fn metadata() -> TitleMetadata {
    let episode = |(season, number)| PartMetadata {
        running_minutes: Some(60),
        season: Some(season),
        number: Some(number),
        release_dates: ReleaseDates {
            air: Some(format!("202{season}-03-0{number}")),
            ..ReleaseDates::default()
        },
        ..PartMetadata::default()
    };
    TitleMetadata {
        kind: Kind::Show,
        status: None,
        name: "Quay Street".into(),
        year: Some(2021),
        ids: ExternalIds {
            tmdb_id: Some(SHOW),
            ..ExternalIds::default()
        },
        parts: (1..=3)
            .flat_map(|season| (1..=3).map(move |number| (season, number)))
            .map(episode)
            .collect(),
        poster: None,
        aliases: Vec::new(),
        original_name: None,
        overview: None,
        facts: Default::default(),
        orders: Vec::new(),
        language_names: Vec::new(),
    }
}

/// A site's word search: asked `Sxx` it finds the Releases naming that season, so
/// `S01-S02` is found by both seasons' searches.
struct SeasonSearch {
    feed: Arc<FakeFeed>,
}

impl IndexerProtocol for SeasonSearch {
    fn search<'a>(
        &'a self,
        query: &'a SearchQuery,
    ) -> BoxFuture<'a, Result<Vec<Release>, OperationError>> {
        let season = query.season.map(|season| format!("S{season:02}"));
        let search = self.feed.search(query);
        Box::pin(async move {
            let found = search.await?;
            Ok((found.into_iter())
                .filter(|release| {
                    season.as_ref().is_none_or(|season| {
                        (release.name.split(|c: char| !c.is_ascii_alphanumeric()))
                            .any(|word| word.eq_ignore_ascii_case(season))
                    })
                })
                .collect())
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

struct Harness {
    world: World,
    feed: Arc<FakeFeed>,
    engine: Engine,
}

impl Harness {
    /// A Tracker that holds `names`, 10 GB a season.
    fn new(names: &[&str]) -> Self {
        let world = World::new();
        let feed = FakeFeed::finding(Vec::new());
        let tracker = Arc::new(SeasonSearch { feed: feed.clone() });
        let plugins = Plugins {
            metadata_source: Arc::new(FakeMetadataSource {
                titles: vec![metadata()],
            }),
            indexers: common::indexers(vec![("tracker", tracker)]),
            profiles: profiles(),
            ..world.plugins()
        };
        let engine = world.engine_as(
            Mode::default(),
            world.settings(),
            plugins,
            world.library_config.clone(),
        );
        let h = Self {
            world,
            feed,
            engine,
        };
        h.hold(names);
        h
    }

    /// The Tracker now holds `names`.
    fn hold(&self, names: &[&str]) {
        let seasons = |name: &str| name.matches('S').count() as u64;
        self.feed.find(
            (names.iter())
                .map(|name| Release {
                    bytes: Some(10_000_000_000 * seasons(name).max(1)),
                    seeders: Some(20),
                    ..common::release_from("tracker", name)
                })
                .collect(),
        );
    }

    async fn call(&self, name: &str, input: Value) -> Value {
        let registry = self.world.registry_with(&profiles(), &self.engine);
        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        registry.call(context, name, input).await.unwrap()
    }

    /// The show wanted for `seasons`, the rest left out by hand.
    async fn add(&self, seasons: &[u32]) {
        let parts: Vec<Value> = (seasons.iter())
            .flat_map(|&season| {
                (1..=3).map(move |number| json!({"season": season, "number": number}))
            })
            .collect();
        let input = json!({
            "kind": "show", "name": "Quay Street", "year": 2021, "ids": {"tmdb_id": SHOW},
            "profile_id": "hd",
            "scope": {"selection": {"parts": parts}, "future": false},
        });
        self.call("want_add", input).await;
    }

    /// A few minutes of the worker.
    async fn run(&self) {
        let start = now();
        for minute in 0..3 {
            let at = start + minute * MINUTE;
            self.engine.follow(at).await;
            self.engine.pace_at(at).await;
            self.engine.tick_at(at).await.unwrap();
        }
    }

    /// The Want searched again, as a person asks, and a few minutes of the worker.
    async fn search_again(&self) {
        let listed = self.call("want_list", json!({})).await;
        let want_id = listed["items"][0]["id"].clone();
        self.call("want_search", json!({"want_id": want_id})).await;
        self.run().await;
    }

    /// What was sent to the client, each with the episodes its Job holds.
    async fn taken(&self) -> Vec<(String, Vec<String>)> {
        let listed = self.call("job_list", json!({})).await;
        let mut taken: Vec<(String, Vec<String>)> = (listed["items"].as_array().unwrap().iter())
            .filter(|job| job["state"] != "canceled" && job["state"] != "failed")
            .filter_map(|job| {
                let name = job["release_name"].as_str()?.to_owned();
                let mut parts: Vec<String> = (job["part_numbers"].as_array().unwrap().iter())
                    .map(|p| {
                        let n = |key: &str| p[key].as_u64().unwrap();
                        format!("S{:02}E{:02}", n("season"), n("number"))
                    })
                    .collect();
                parts.sort();
                Some((name, parts))
            })
            .collect();
        taken.sort();
        let added: Vec<String> = self
            .world
            .client
            .added()
            .into_iter()
            .map(|r| r.name)
            .collect();
        let mut names: Vec<String> = taken.iter().map(|(name, _)| name.clone()).collect();
        names.sort();
        let mut added_sorted = added.clone();
        added_sorted.sort();
        assert_eq!(added_sorted, names, "each Job's Release is added once");
        taken
    }
}

fn season(season: u32) -> Vec<String> {
    (1..=3)
        .map(|number| format!("S{season:02}E{number:02}"))
        .collect()
}

fn seasons(of: &[u32]) -> Vec<String> {
    of.iter().flat_map(|&s| season(s)).collect()
}

/// Season 2 is out only inside `S01-S02`. Season 1's search passes over the pack for its own
/// pack and waits for season 2's search, which takes `S01-S02` for both: one download.
///
/// Mutation: `waits` never set: season 1 takes `S01` and season 2 takes `S01-S02` too.
#[tokio::test(start_paused = true)]
async fn season_2_out_only_in_a_pack_with_season_1_is_one_download_for_both() {
    let h = Harness::new(&[S01, S01_S02]);
    h.add(&[1, 2]).await;
    h.run().await;
    assert_eq!(h.taken().await, [(S01_S02.to_owned(), seasons(&[1, 2]))]);
}

/// Season 1 already took its own pack; season 2 comes out later only inside `S01-S02`. The
/// pack is taken for season 2 alone, and season 1 keeps its own.
#[tokio::test(start_paused = true)]
async fn a_season_that_took_its_own_pack_keeps_it_beside_a_later_pack_of_both() {
    let h = Harness::new(&[S01]);
    h.add(&[1, 2]).await;
    h.run().await;
    h.hold(&[S01, S01_S02]);
    h.search_again().await;
    assert_eq!(
        h.taken().await,
        [(S01_S02.to_owned(), season(2)), (S01.to_owned(), season(1))]
    );
}

/// Three seasons wanted; `S01-S02` covers two and season 3 has its own pack. The pack is
/// taken once for seasons 1 and 2.
#[tokio::test(start_paused = true)]
async fn of_three_seasons_one_pack_covers_two_and_is_taken_once() {
    let h = Harness::new(&[S01_S02, S03]);
    h.add(&[1, 2, 3]).await;
    h.run().await;
    assert_eq!(
        h.taken().await,
        [
            (S01_S02.to_owned(), seasons(&[1, 2])),
            (S03.to_owned(), season(3))
        ]
    );
}

/// The pack of several seasons is out first and taken for both; season 2's own pack comes
/// out later, and a later search takes nothing.
#[tokio::test(start_paused = true)]
async fn a_pack_taken_first_leaves_a_later_season_pack_untaken() {
    let h = Harness::new(&[S01_S02]);
    h.add(&[1, 2]).await;
    h.run().await;
    h.hold(&[S01_S02, S02]);
    h.search_again().await;
    assert_eq!(h.taken().await, [(S01_S02.to_owned(), seasons(&[1, 2]))]);
}
