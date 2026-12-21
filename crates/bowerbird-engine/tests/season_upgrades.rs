//! Held episodes of one season that want better (#1641): the backlog search asks for the season
//! once, as it does for missing episodes (BEHAVIORS.md 3.4). It then asks alone, at its own pace,
//! for each episode that season search left unsettled. A search you ask for (`want_search`) or a
//! new Profile groups them the same way (#1645). A restart repeats none of these searches (#1784).
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

mod common;

use std::sync::Arc;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::PartId;
use bowerbird_core::id::TitleId;
use bowerbird_core::plugin::{FeedPage, FetchedLink, IndexerProtocol, PageToken, SearchQuery};
use bowerbird_core::{
    CallContext, Caller, Kind, OperationError, PartState, Registry, Release, Title,
};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_rules::Profiles;
use bowerbird_wants::want;
use common::{World, now};
use futures::future::BoxFuture;
use serde_json::{Value, json};

const MINUTE: i64 = 60;
const HOUR: i64 = 60 * MINUTE;
const EPISODES: u32 = 10;

/// A Tracker whose season search finds `season` and whose episode search finds nothing,
/// as a site that lists a season pack under the season alone.
struct PacksOnly {
    feed: Arc<FakeFeed>,
    /// Whether it has a Feed, so a gap in it can open; an empty one.
    followed: bool,
}

impl PacksOnly {
    /// `(season, number)` of each search, in order.
    fn asked(&self) -> Vec<(Option<u32>, Option<u32>)> {
        (self.feed.queries().into_iter())
            .map(|query| (query.season, query.number))
            .collect()
    }
}

impl IndexerProtocol for PacksOnly {
    fn search<'a>(
        &'a self,
        query: &'a SearchQuery,
    ) -> BoxFuture<'a, Result<Vec<Release>, OperationError>> {
        let episode = query.number.is_some();
        let search = self.feed.search(query);
        Box::pin(async move {
            let found = search.await?;
            Ok(if episode { Vec::new() } else { found })
        })
    }

    fn has_feed(&self) -> bool {
        self.followed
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
    tracker: Arc<PacksOnly>,
    engine: Engine,
    registry: Registry,
    plugins: Plugins,
    profiles: Profiles,
    title_id: TitleId,
    parts: Vec<PartId>,
}

impl Harness {
    /// Season 1 of a show, its ten episodes held at 1080p under a Profile that wants
    /// 2160p; the Tracker's season search finds `pack`.
    async fn new(pack: &str) -> Self {
        Self::under(pack, "uhd").await
    }

    /// [`Harness::new`] under `profile`: `hd` wants nothing better than 1080p.
    async fn under(pack: &str, profile: &str) -> Self {
        Self::built(pack, profile, false).await
    }

    /// [`Harness::new`] with a Tracker that has a Feed.
    async fn followed(pack: &str) -> Self {
        Self::built(pack, "uhd", true).await
    }

    async fn built(pack: &str, profile: &str, followed: bool) -> Self {
        let world = World::with_media_paths(|dir| vec![("shows", dir.join("shows"))]);
        let found = vec![Release {
            bytes: None,
            ..common::release_from("tracker", pack)
        }];
        let tracker = Arc::new(PacksOnly {
            feed: FakeFeed::finding(found),
            followed,
        });
        let profiles = common::profiles(json!({
            "uhd": {
                "levels": [{ "resolution": "2160p" }, { "resolution": "1080p" }],
                "choose_after": "0s",
            },
            "hd": { "levels": [{ "resolution": "1080p" }], "choose_after": "0s" },
        }));
        let plugins = Plugins {
            indexers: common::indexers(vec![("tracker", tracker.clone())]),
            profiles: profiles.clone(),
            ..world.plugins()
        };
        let engine = world.engine(world.settings(), plugins.clone());
        let registry = world.registry_with(&profiles, &engine);
        let episodes: Vec<(u32, u32)> = (1..=EPISODES).map(|number| (1, number)).collect();
        let shown = world
            .matched_show("Quiet Harbor", 2024, profile, &episodes, Some(60))
            .await;
        let title_id = shown.title.id.clone();
        let id = title_id.clone();
        let parts = world
            .store
            .call(move |c| {
                let parts = want::parts(c, &id)?;
                for part in &parts {
                    want::set_part_state(c, &part.id, PartState::Available)?;
                    let number = part.number.unwrap();
                    let path = format!("Quiet Harbor (2024)/Season 01/S01E{number:02}.mkv");
                    let quality = r#"{"source":"web_dl","resolution":"1080p","modifier":null}"#;
                    common::hold(c, &part.id, "shows", &path, 1000, quality)?;
                }
                Ok(parts.into_iter().map(|part| part.id).collect())
            })
            .await
            .unwrap();
        Self {
            world,
            tracker,
            engine,
            registry,
            plugins,
            profiles,
            title_id,
            parts,
        }
    }

    /// The app stops and starts again on the same folder: a new store and Engine. The
    /// Tracker is outside the app and keeps what it was asked.
    async fn restart(&mut self) {
        self.world.store = bowerbird_wants::testing::store(self.world.dir.path());
        self.engine = (self.world).engine(self.world.settings(), self.plugins.clone());
        self.registry = self.world.registry_with(&self.profiles, &self.engine);
    }

    /// How many calls the Tracker has had after each five minutes of `minutes`, from `start`.
    async fn calls(&self, start: i64, minutes: std::ops::Range<i64>) -> Vec<usize> {
        let mut calls = Vec::new();
        for minute in minutes.step_by(5) {
            let at = start + minute * MINUTE;
            self.engine.pace_at(at).await;
            self.engine.tick_at(at).await.unwrap();
            calls.push(self.tracker.asked().len());
        }
        calls
    }

    /// `name` called as a person does.
    async fn call(&self, name: &str, input: Value) -> Value {
        let caller = Caller::User(bowerbird_core::id::UserId::generate());
        let context = CallContext { caller };
        self.registry.call(context, name, input).await.unwrap()
    }

    /// The backlog search at its own spacing for `hours`, from `start`.
    async fn backlog_search(&self, start: i64, hours: i64) {
        for at in (0..hours * HOUR).step_by(15 * 60) {
            self.engine.pace_at(start + at).await;
            self.engine.tick_at(start + at).await.unwrap();
        }
    }

    fn taken(&self) -> Vec<String> {
        let added = self.world.client.added().into_iter();
        added.map(|release| release.name).collect()
    }

    /// The Parts the Job that took `release` holds.
    async fn held_by(&self, release: &str) -> Vec<PartId> {
        let release = release.to_owned();
        let mut held: Vec<PartId> = self
            .world
            .store
            .call(move |c| {
                let mut statement = c.prepare(
                    "SELECT job_part.part_id FROM job_part JOIN job ON job.id = job_part.job_id
                     WHERE json_extract(job.body, '$.release.name') = ?1",
                )?;
                let rows = statement.query_map([release], |r| r.get::<_, PartId>(0))?;
                Ok(rows.collect::<Result<Vec<_>, _>>()?)
            })
            .await
            .unwrap();
        held.sort();
        held
    }
}

#[tokio::test(start_paused = true)]
async fn ten_held_episodes_wanting_better_are_one_season_search() {
    let pack = "Quiet.Harbor.S01.2160p.WEB-DL-X";
    let h = Harness::new(pack).await;
    h.backlog_search(now(), 6).await;
    assert_eq!(h.tracker.asked(), [(Some(1), None)], "one season search");
    assert_eq!(h.taken(), [pack], "one pick");
    let mut all = h.parts.clone();
    all.sort();
    assert_eq!(h.held_by(pack).await, all, "for all ten");
}

/// The season, then the two it left, each alone: the season just asked is not asked again
/// (#2787).
const ASKED: [(Option<u32>, Option<u32>); 3] =
    [(Some(1), None), (Some(1), Some(9)), (Some(1), Some(10))];

#[tokio::test(start_paused = true)]
async fn episodes_the_season_search_leaves_are_then_searched_alone() {
    let pack = "Quiet.Harbor.S01E01-08.2160p.WEB-DL-X";
    let h = Harness::new(pack).await;
    h.backlog_search(now(), 6).await;
    let asked = ASKED;
    assert_eq!(h.tracker.asked(), asked, "the season, then the two it left");
    assert_eq!(h.taken(), [pack]);
    assert_eq!(h.held_by(pack).await.len(), 8);
}

#[tokio::test(start_paused = true)]
async fn want_search_asks_for_a_season_of_held_episodes_once() {
    let pack = "Quiet.Harbor.S01.2160p.WEB-DL-X";
    let h = Harness::new(pack).await;
    h.call("want_search", json!({ "title_id": h.title_id }))
        .await;
    h.backlog_search(now(), 6).await;
    assert_eq!(h.tracker.asked(), [(Some(1), None)], "one call, not ten");
    assert_eq!(h.taken(), [pack]);
    let mut all = h.parts.clone();
    all.sort();
    assert_eq!(h.held_by(pack).await, all);
}

#[tokio::test(start_paused = true)]
async fn a_new_profiles_season_search_leaves_the_rest_to_be_searched_alone() {
    let pack = "Quiet.Harbor.S01E01-08.2160p.WEB-DL-X";
    let h = Harness::under(pack, "hd").await;
    let input = json!({ "title_id": h.title_id, "profile_id": "uhd" });
    h.call("title_set", input).await;
    h.backlog_search(now(), 6).await;
    let asked = ASKED;
    assert_eq!(h.tracker.asked(), asked, "the season, then the two it left");
    assert_eq!(h.taken(), [pack]);
    assert_eq!(h.held_by(pack).await.len(), 8);
}

/// #3115: while the backlog search hurries after a gap in a Feed, a search every two
/// minutes, the ten episodes a season search left are still asked one per usual spacing.
/// The season holds only a 720p pack, which fits no Level.
///
/// Mutation: `alone_spacing` always None: they are asked two minutes apart.
#[tokio::test(start_paused = true)]
async fn while_hurrying_after_a_gap_the_episodes_a_season_left_keep_the_usual_pace() {
    let h = Harness::followed("Quiet.Harbor.S01.720p.WEB-DL-X").await;
    let start = now();
    h.engine.follow(start).await;
    let opened = bowerbird_core::date::timestamp(start);
    (h.world.store)
        .call(move |c| {
            c.execute(
                "UPDATE feed SET body = json_set(body, '$.row.gap_opened_at', ?1)",
                [&opened],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let mut asked_at = Vec::new();
    for minute in 0..160 {
        let before = h.tracker.asked().len();
        h.engine.pace_at(start + minute * MINUTE).await;
        h.engine.tick_at(start + minute * MINUTE).await.unwrap();
        if h.tracker.asked().len() > before {
            asked_at.push(minute);
        }
    }
    let alone = (1..=EPISODES).map(|number| (Some(1), Some(number)));
    let asked: Vec<_> = std::iter::once((Some(1), None)).chain(alone).collect();
    assert_eq!(
        h.tracker.asked(),
        asked,
        "the season, then each episode alone"
    );
    let usual: Vec<i64> = (0..=10).map(|n| n * 15).collect();
    assert_eq!(asked_at, usual, "the usual 15 minutes apart, not 2");
}

/// Restarted ten minutes in, between the season search and the first episode it left, the
/// backlog search asks the Tracker what it asks with no restart, at the same times (#1784).
#[tokio::test(start_paused = true)]
async fn a_restart_repeats_no_backlog_search() {
    let pack = "Quiet.Harbor.S01E01-08.2160p.WEB-DL-X";
    let start = now();
    let kept = Harness::new(pack).await;
    let unbroken = kept.calls(start, 0..6 * 60).await;
    let mut h = Harness::new(pack).await;
    let mut calls = h.calls(start, 0..10).await;
    h.restart().await;
    calls.extend(h.calls(start, 10..6 * 60).await);
    assert_eq!(calls, unbroken);
    let asked = ASKED;
    assert_eq!(
        h.tracker.asked(),
        asked,
        "the season once, then the two it left"
    );
}
