//! A pack of extras holds no episode (#2358), and a season pack's size per hour is over every
//! episode it holds.
#![allow(clippy::unwrap_used, reason = "tests")]

mod common;

use std::sync::Arc;

use bowerbird_core::fake::{FakeFeed, FakeMetadataSource};
use bowerbird_core::id::UserId;
use bowerbird_core::plugin::{PartMetadata, ReleaseDates, TitleMetadata};
use bowerbird_core::{CallContext, Caller, ExternalIds, Kind, Mode, Release};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_rules::{EXTRAS_REFUSED, Profiles};
use common::{World, now};
use serde_json::{Value, json};

const MINUTE: i64 = 60;
const SHOW: u64 = 700_358;
const EPISODES: u32 = 6;
const GB: u64 = 1_000_000_000;

/// One Level and no size range: only the episodes a Release holds can refuse it.
fn profiles() -> Profiles {
    common::profiles(json!({"hd": {
        "levels": [{ "resolution": "1080p" }],
        "choose_after": "0s",
    }}))
}

/// `name`'s season 1: six hour-long episodes, all out.
fn show(name: &str) -> TitleMetadata {
    let episode = |number| PartMetadata {
        absolute: None,
        tvdb_id: None,
        running_minutes: Some(60),
        season: Some(1),
        number: Some(number),
        name: None,
        release_dates: ReleaseDates {
            air: Some(format!("2021-03-0{number}")),
            ..ReleaseDates::default()
        },
    };
    TitleMetadata {
        kind: Kind::Show,
        status: None,
        name: name.into(),
        year: Some(2021),
        ids: ExternalIds {
            tmdb_id: Some(SHOW),
            ..ExternalIds::default()
        },
        parts: (1..=EPISODES).map(episode).collect(),
        poster: None,
        aliases: Vec::new(),
        original_name: None,
        overview: None,
        facts: Default::default(),
        orders: Vec::new(),
    }
}

struct Harness {
    world: World,
    engine: Engine,
    name: &'static str,
}

impl Harness {
    /// `name` is wanted for `parts` of season 1, or all of it; the Tracker finds `found`.
    async fn wanted(name: &'static str, parts: Option<&[u32]>, found: Vec<Release>) -> Self {
        let world = World::new();
        let tracker = FakeFeed::new(true);
        tracker.find(found);
        let plugins = Plugins {
            metadata_source: Arc::new(FakeMetadataSource {
                titles: vec![show(name)],
            }),
            indexers: common::indexers(vec![("tracker", tracker.clone())]),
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
            engine,
            name,
        };
        let selection = match parts {
            Some(numbers) => json!({"parts": numbers.iter()
                .map(|n| json!({"season": 1, "number": n}))
                .collect::<Vec<_>>()}),
            None => json!({"seasons": [1]}),
        };
        let input = json!({
            "kind": "show", "name": name, "year": 2021, "ids": {"tmdb_id": SHOW},
            "profile_id": "hd",
            "scope": {"selection": selection, "future": false},
        });
        h.call("want_add", input).await;
        let start = now();
        for minute in 0..3 {
            let at = start + minute * MINUTE;
            h.engine.follow(at).await;
            h.engine.pace_at(at).await;
            h.engine.tick_at(at).await.unwrap();
        }
        h
    }

    async fn call(&self, name: &str, input: Value) -> Value {
        let registry = self.world.registry_with(&profiles(), &self.engine);
        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        registry.call(context, name, input).await.unwrap()
    }

    /// Every judged step about `release`, on `job_get`.
    async fn judged(&self, release: &str) -> Vec<Value> {
        let jobs = self.call("job_list", json!({})).await;
        let mut judged = Vec::new();
        for job in jobs["items"].as_array().unwrap() {
            let job = self.call("job_get", json!({ "job_id": job["id"] })).await;
            judged.extend(
                (job["steps"].as_array().unwrap().iter())
                    .filter(|s| s["release_name"] == release && s["detail"]["name"] == "judged")
                    .cloned(),
            );
        }
        assert!(!judged.is_empty(), "{} never judged {release}", self.name);
        judged
    }

    fn taken(&self) -> Vec<String> {
        self.world
            .client
            .added()
            .into_iter()
            .map(|r| r.name)
            .collect()
    }
}

fn sized(name: &str, bytes: u64) -> Release {
    Release {
        bytes: Some(bytes),
        ..common::release_from("tracker", name)
    }
}

const EXTRAS: &str = "Fernhollow.S01.EXTRAS.1080p.WEB-DL.AAC2.0.H.264-GRP";

/// Mutation: the show parser never setting `extras`: the pack is taken for all six.
#[tokio::test(start_paused = true)]
async fn an_extras_pack_is_refused_for_a_season_want() {
    let h = Harness::wanted("Fernhollow", None, vec![sized(EXTRAS, 6 * GB)]).await;
    assert_eq!(h.taken(), Vec::<String>::new());
    for step in h.judged(EXTRAS).await {
        assert_eq!(step["outcome"], "rejected", "{step:#}");
        assert_eq!(step["reason"], EXTRAS_REFUSED, "{step:#}");
    }
}

/// Mutation: the show parser never setting `extras`: it is refused only as it also holds
/// S01E02.
#[tokio::test(start_paused = true)]
async fn an_extras_pack_is_refused_for_an_episode_want() {
    let h = Harness::wanted("Fernhollow", Some(&[1]), vec![sized(EXTRAS, GB)]).await;
    assert_eq!(h.taken(), Vec::<String>::new());
    for step in h.judged(EXTRAS).await {
        assert_eq!(step["outcome"], "rejected", "{step:#}");
        assert_eq!(step["reason"], EXTRAS_REFUSED, "{step:#}");
    }
}

/// Mutation: `extras` read from the show's name: the pack is refused.
#[tokio::test(start_paused = true)]
async fn a_season_pack_of_a_show_named_with_an_extras_word_is_a_pack() {
    const PACK: &str = "Bonus.Track.S01.1080p.WEB-DL-GRP";
    let h = Harness::wanted("Bonus Track", None, vec![sized(PACK, 6 * GB)]).await;
    assert_eq!(h.taken(), [PACK]);
}

/// Mutation: Decide's running time over one episode: the step reads 6GB/h.
#[tokio::test(start_paused = true)]
async fn a_season_packs_size_per_hour_in_a_step_is_over_every_episode_it_holds() {
    const PACK: &str = "Fernhollow.S01.1080p.WEB-DL-GRP";
    let h = Harness::wanted("Fernhollow", None, vec![sized(PACK, 6 * GB)]).await;
    assert_eq!(h.taken(), [PACK]);
    let step = h.judged(PACK).await.remove(0);
    assert_eq!(step["detail"]["parts"], EPISODES, "{step:#}");
    assert_eq!(step["detail"]["per_hour"], "1GB/h", "{step:#}");
}
