//! Pick Release on an episode of a later season (BEHAVIORS.md 1.13).
#![allow(clippy::unwrap_used, reason = "tests")]

mod common;

use std::sync::Arc;

use bowerbird_core::fake::{FakeFeed, FakeMetadataSource};
use bowerbird_core::id::UserId;
use bowerbird_core::plugin::{PartMetadata, ReleaseDates, TitleMetadata};
use bowerbird_core::{CallContext, Caller, ExternalIds, Kind, Mode, OperationError};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_rules::Profiles;
use common::{World, now};
use serde_json::{Value, json};

const MINUTE: i64 = 60;
const SHOW: u64 = 700_102;

fn profiles() -> Profiles {
    common::profiles(json!({"hd": {
        "levels": [{ "resolution": "1080p" }],
        "choose_after": "0s",
    }}))
}

/// Two seasons of two episodes, all out.
fn fernhollow() -> TitleMetadata {
    let episode = |season, number| PartMetadata {
        absolute: None,
        running_minutes: None,
        season: Some(season),
        number: Some(number),
        name: None,
        release_dates: ReleaseDates {
            air: Some(format!("202{season}-03-0{number}")),
            ..ReleaseDates::default()
        },
        tvdb_id: None,
    };
    TitleMetadata {
        kind: Kind::Show,
        status: None,
        name: "Fernhollow".into(),
        year: Some(2021),
        ids: ExternalIds {
            tmdb_id: Some(SHOW),
            ..ExternalIds::default()
        },
        parts: vec![episode(1, 1), episode(1, 2), episode(2, 1), episode(2, 2)],
        poster: None,
        aliases: Vec::new(),
        original_name: None,
        overview: None,
        facts: Default::default(),
        orders: Vec::new(),
        language_names: Vec::new(),
    }
}

struct Harness {
    world: World,
    tracker: Arc<FakeFeed>,
    engine: Engine,
}

impl Harness {
    fn new() -> Self {
        let world = World::new();
        let tracker = Arc::new(FakeFeed {
            has_feed: true,
            terms: Some("Fernhollow S02E01".into()),
            ..FakeFeed::default()
        });
        let engine = Self::engine(&world, &tracker);
        Self {
            world,
            tracker,
            engine,
        }
    }

    fn engine(world: &World, tracker: &Arc<FakeFeed>) -> Engine {
        let plugins = Plugins {
            metadata_source: Arc::new(FakeMetadataSource {
                titles: vec![fernhollow()],
            }),
            indexers: common::indexers(vec![("tracker", tracker.clone())]),
            profiles: profiles(),
            ..world.plugins()
        };
        world.engine_as(
            Mode::default(),
            world.settings(),
            plugins,
            world.library_config.clone(),
        )
    }

    /// A fresh Engine over the same store, client and Tracker.
    fn restart(&mut self) {
        self.engine = Self::engine(&self.world, &self.tracker);
    }

    async fn call(&self, name: &str, input: Value) -> Result<Value, OperationError> {
        let registry = self.world.registry_with(&profiles(), &self.engine);
        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        registry.call(context, name, input).await
    }

    async fn run(&self, at: i64) {
        self.engine.follow(at).await;
        self.engine.pace_at(at).await;
        self.engine.tick_at(at).await.unwrap();
    }

    /// Fernhollow wanted under `hd` and matched; its Title's id.
    async fn wanted(&self) -> Value {
        let input = json!({
            "kind": "show", "name": "Fernhollow", "year": 2021, "ids": {"tmdb_id": SHOW},
            "profile_id": "hd",
        });
        let added = self.call("want_add", input).await.unwrap();
        // Behind the wall clock, so a match stamped by the wall clock and not by the round's
        // `now` hides the round's own search (#1986).
        let start = now() - 10 * MINUTE;
        for minute in 0..3 {
            self.run(start + minute * MINUTE).await;
        }
        let got = self
            .call("want_get", json!({"want_id": added["id"]}))
            .await
            .unwrap();
        got["want"]["title"]["id"].clone()
    }

    fn last_asked(&self) -> (Option<u32>, Option<u32>) {
        let asked = self.tracker.queries().last().cloned().unwrap();
        (asked.season, asked.number)
    }
}

/// Pick Release on one episode of season 2 asks the Trackers for that episode, even while
/// season 1 is still missing.
#[tokio::test(start_paused = true)]
async fn listing_an_episode_of_season_2_asks_for_that_episode() {
    let h = Harness::new();
    let title_id = h.wanted().await;
    let input = json!({"title_id": title_id, "season": 2, "episode": 1});
    let before = h.tracker.queries().len();
    h.call("release_list", input).await.unwrap();
    let asked: Vec<_> = (h.tracker.queries().into_iter().skip(before))
        .map(|q| (q.season, q.number))
        .collect();
    // Finding nothing, it asks the season too (#2784).
    assert_eq!(asked, [(Some(2), Some(1)), (Some(2), None)]);
}

/// A list for a whole later season asks for that season, no episode.
#[tokio::test(start_paused = true)]
async fn listing_season_2_asks_for_season_2() {
    let h = Harness::new();
    let title_id = h.wanted().await;
    let input = json!({"title_id": title_id, "season": 2});
    h.call("release_list", input).await.unwrap();
    assert_eq!(h.last_asked(), (Some(2), None));
}

/// A pick by name with no list kept searches the episode its name gives, and takes it.
#[tokio::test(start_paused = true)]
async fn a_pick_with_no_kept_list_searches_the_episode_its_name_gives() {
    let h = Harness::new();
    let title_id = h.wanted().await;
    let name = "Fernhollow.S02E01.1080p.WEB-DL-GRP";
    h.tracker.find(vec![common::release_from("tracker", name)]);
    let input = json!({"title_id": title_id, "release_name": name});
    let picked = h.call("want_search", input).await.unwrap();
    assert_eq!(h.last_asked(), (Some(2), Some(1)));
    assert_eq!(picked["jobs"].as_array().unwrap().len(), 1, "{picked}");
}

/// BEHAVIORS.md 1.24: a list for an episode a running Job holds lists it, that Job's Release
/// read Running.
#[tokio::test(start_paused = true)]
async fn listing_an_episode_a_running_job_holds_lists_it_running() {
    let h = Harness::new();
    let title_id = h.wanted().await;
    let name = "Fernhollow.S02E01.1080p.WEB-DL-GRP";
    let other = "Fernhollow.S02E01.1080p.WEB-DL-OTHER";
    h.tracker.find(vec![
        common::release_from("tracker", name),
        common::release_from("tracker", other),
    ]);
    let input = json!({"title_id": title_id, "release_name": name});
    h.call("want_search", input).await.unwrap();
    h.run(now()).await;
    let input = json!({"title_id": title_id, "season": 2, "episode": 1});
    let listed = h.call("release_list", input).await.unwrap();
    assert_eq!(listed["running_release"], name, "{listed:#}");
    let rows = listed["releases"].as_array().unwrap();
    let row = |name: &str| rows.iter().find(|row| row["name"] == name).unwrap().clone();
    assert_eq!(row(name)["ruled_out"], "Running", "{listed:#}");
    assert_eq!(row(name)["pickable"], false, "{listed:#}");
    assert_eq!(row(other)["pickable"], true, "{listed:#}");
}

/// BEHAVIORS.md 1.24: a pick of one episode out of a running season pack takes that episode
/// alone. The pack goes on for the other.
/// Mutation: `give_to_pick` taking nothing: the pick's start finds the pack holding the
/// episode and fails.
#[tokio::test(start_paused = true)]
async fn a_pick_of_one_episode_out_of_a_running_pack_leaves_it_the_rest() {
    let h = Harness::new();
    let title_id = h.wanted().await;
    let pack = "Fernhollow.S02.1080p.WEB-DL-GRP";
    let single = "Fernhollow.S02E01.1080p.WEB-DL-OTHER";
    h.tracker.find(vec![
        common::release_from("tracker", pack),
        common::release_from("tracker", single),
    ]);
    let input = json!({"title_id": title_id, "release_name": pack});
    h.call("want_search", input).await.unwrap();
    let start = now();
    h.run(start).await;
    let input = json!({"title_id": title_id, "season": 2, "episode": 1});
    let listed = h.call("release_list", input).await.unwrap();
    assert_eq!(listed["running_release"], pack, "{listed:#}");

    let input = json!({"title_id": title_id, "release_name": single});
    h.call("want_search", input).await.unwrap();
    for minute in 1..=3 {
        h.run(start + minute * MINUTE).await;
    }
    let added: Vec<String> = (h.world.client.added().into_iter())
        .map(|release| release.name)
        .collect();
    assert_eq!(added, [pack, single]);
    assert_eq!(h.world.client.removed(), [], "the pack goes on");
    let got = h
        .call("title_get", json!({"title_id": title_id}))
        .await
        .unwrap();
    let jobs: Vec<(String, usize)> = (got["jobs"].as_array().unwrap().iter())
        .map(|job| {
            let parts = job["part_ids"].as_array().unwrap().len();
            (job["release_name"].as_str().unwrap_or("").to_owned(), parts)
        })
        .collect();
    assert!(jobs.contains(&(pack.to_owned(), 1)), "{jobs:?}");
    assert!(jobs.contains(&(single.to_owned(), 1)), "{jobs:?}");
}

/// #1998: a season pack Decide chose, shrunk by a pick to one episode, is not judged again
/// after a restart: its Profile never changed, so it keeps downloading even once a single
/// for its last episode turns up.
/// Mutation: `Engine::ruled_out` judging a Job first seen after a start whatever its
/// `judged_under`: the pack, now one episode, is ruled out and replaced by the single.
#[tokio::test(start_paused = true)]
async fn a_restart_leaves_a_pack_a_pick_shrank_downloading() {
    let mut h = Harness::new();
    let pack = "Fernhollow.S02.1080p.WEB-DL-GRP";
    h.tracker.find(vec![common::release_from("tracker", pack)]);
    let title_id = h.wanted().await;
    let added = |h: &Harness| -> Vec<String> {
        (h.world.client.added().into_iter())
            .map(|release| release.name)
            .collect()
    };
    assert_eq!(added(&h), [pack]);

    let single = "Fernhollow.S02E01.1080p.WEB-DL-OTHER";
    let last = "Fernhollow.S02E02.1080p.WEB-DL-OTHER";
    h.tracker.find(vec![
        common::release_from("tracker", pack),
        common::release_from("tracker", single),
    ]);
    let input = json!({"title_id": title_id, "release_name": single});
    h.call("want_search", input).await.unwrap();
    let start = now();
    for minute in 1..=3 {
        h.run(start + minute * MINUTE).await;
    }
    assert_eq!(added(&h), [pack, single]);

    h.restart();
    h.tracker.publish([common::release_from("tracker", last)]);
    for minute in 4..=6 {
        h.run(start + minute * MINUTE).await;
    }
    assert_eq!(h.world.client.removed(), [], "the pack goes on");
    assert_eq!(added(&h), [pack, single]);
    let input = json!({"title_id": title_id});
    let refusals = h.call("refusal_list", input).await.unwrap();
    assert_eq!(refusals["refusals"], json!([]), "{refusals:#}");
}

/// #1856, #2636: a list says what each Tracker was asked and how many Releases it brought.
#[tokio::test(start_paused = true)]
async fn an_empty_list_says_what_each_tracker_was_asked() {
    let h = Harness::new();
    let title_id = h.wanted().await;
    let input = json!({"title_id": title_id, "season": 2, "episode": 1});
    let listed = h.call("release_list", input).await.unwrap();
    assert_eq!(
        listed["terms"],
        json!([
            {"indexer_id": "tracker", "terms": "Fernhollow S02E01", "releases": 0},
            {"indexer_id": "tracker", "terms": "Fernhollow S02E01", "releases": 0},
        ])
    );
    let name = "Fernhollow.S02E02.1080p.WEB-DL-GRP";
    h.tracker.find(vec![common::release_from("tracker", name)]);
    let input = json!({"title_id": title_id, "season": 2, "episode": 2});
    let listed = h.call("release_list", input).await.unwrap();
    assert_eq!(
        listed["terms"],
        json!([{"indexer_id": "tracker", "terms": "Fernhollow S02E01", "releases": 1}])
    );
}

/// #1856: a Want whose search found nothing says what each Tracker was asked.
#[tokio::test(start_paused = true)]
async fn a_want_that_found_nothing_says_what_each_tracker_was_asked() {
    let h = Harness::new();
    h.wanted().await;
    let wants = h.call("want_list", json!({})).await.unwrap();
    let want_id = wants["items"][0]["id"].clone();
    let got = h
        .call("want_get", json!({"want_id": want_id}))
        .await
        .unwrap();
    let missed = got["want"]["missed"].as_array().unwrap();
    assert!(!missed.is_empty(), "{got}");
    for one in missed {
        assert_eq!(one["lead"], "Nothing found", "{one}");
        assert_eq!(
            one["terms"],
            json!([{ "indexer_id": "tracker", "terms": "Fernhollow S02E01", "releases": 0 }]),
            "{one}"
        );
    }
}
