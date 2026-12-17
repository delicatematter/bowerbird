//! BEHAVIORS.md 4.3 (#2214): inside one Level a broadcast capture ranks after every other
//! source, below language and a preferred Tracker and above size. A Level still names no
//! source, and a held capture is not replaced for its source alone.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

mod common;

use std::sync::Arc;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{IndexerId, ReleaseId, TitleId, UserId};
use bowerbird_core::{
    CallContext, Caller, Kind, PartState, PlacementRule, Release, Tag, TagOrigin,
};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_rules::Profiles;
use bowerbird_wants::tag;
use common::{World, now};
use serde_json::{Value, json};

const GB: u64 = 1_000_000_000;

/// On target at 5 GB/h over two hours.
const CAPTURE: &str = "Glass.Orchard.2019.1080p.HDTV.x264-A";
/// 8 GB/h: off target.
const WEB: &str = "Glass.Orchard.2019.1080p.WEB-DL.x264-B";

/// One 1080p Level with a target of 5 GB/h, chosen at once.
fn profiles() -> Profiles {
    common::profiles(json!({"hd": {
        "levels": [{ "resolution": "1080p", "min": "1GB/h", "max": "10GB/h",
                     "target": "5GB/h" }],
        "choose_after": "0s",
    }}))
}

/// `name` from the Tracker `indexer`, `gb` GB, published now.
fn offer(indexer: &str, name: &str, gb: u64) -> Release {
    let indexer_id = IndexerId::new(indexer);
    Release {
        id: ReleaseId::of(&indexer_id, name),
        indexer_id,
        bytes: Some(gb * GB),
        seeders: Some(50),
        published_at: Some(bowerbird_core::date::timestamp(now())),
        ..common::release_from(indexer, name)
    }
}

fn context() -> CallContext {
    CallContext {
        caller: Caller::User(UserId::generate()),
    }
}

struct Harness {
    world: World,
    engine: Engine,
}

impl Harness {
    fn new(trackers: &[(&str, &Arc<FakeFeed>)]) -> Self {
        let world = World::new();
        let indexers = (trackers.iter())
            .map(|(id, tracker)| (*id, Arc::clone(tracker) as _))
            .collect();
        let plugins = Plugins {
            indexers: common::indexers(indexers),
            profiles: profiles(),
            ..world.plugins()
        };
        let engine = world.engine(world.settings(), plugins);
        Self { world, engine }
    }

    /// One Tracker finding `found`.
    fn finding(found: Vec<Release>) -> Self {
        let tracker = Arc::new(FakeFeed::default());
        tracker.find(found);
        Self::new(&[("t", &tracker)])
    }

    /// The English film Glass Orchard, two hours, missing and out.
    async fn film(&self) -> TitleId {
        let (want, part_id) = self
            .world
            .matched_film("Glass Orchard", 2019, "hd", PartState::Missing, Some(120))
            .await;
        let id = want.title.id.clone();
        self.world
            .store
            .call(move |c| {
                tag::set(c, &id, &Tag::new("english").unwrap(), TagOrigin::Added)?;
                c.execute(
                    "UPDATE part SET body = json_set(body, '$.release_dates.digital', '2019-06-01')
                     WHERE id = ?1",
                    [&part_id],
                )?;
                Ok(())
            })
            .await
            .unwrap();
        want.title.id
    }

    async fn call(&self, operation: &str, input: Value) -> Value {
        let mut registry = self.world.registry_with(&profiles(), &self.engine);
        bowerbird_rules::register(
            &mut registry,
            &profiles(),
            bowerbird_wants::testing::default_languages(),
            bowerbird_wants::want::title_of(self.world.store.clone()),
            self.engine.decide_of(),
        )
        .unwrap();
        (registry.call(context(), operation, input).await)
            .unwrap_or_else(|error| panic!("{operation}: {}", error.message))
    }

    /// One search: what it sent to the client and its Chosen step's `decided_by`.
    async fn search(&self, title_id: &TitleId) -> (Vec<String>, Value) {
        let jobs = self.engine.search_title(title_id.clone()).await.unwrap();
        self.engine.tick_at(now()).await.unwrap();
        let output = self.world.job_output(&self.engine, &jobs[0]).await;
        let decided_by = (output["steps"].as_array().unwrap().iter())
            .find(|step| step["detail"]["name"] == "chosen")
            .map_or(Value::Null, |step| step["detail"]["decided_by"].clone());
        let taken = (self.world.client.added().into_iter())
            .map(|r| r.name)
            .collect();
        (taken, decided_by)
    }
}

/// A capture on target loses to an off-target web Release of its Level in the search, the
/// pick list and `release_explain`, decided by the capture rung.
///
/// Mutation: the capture rung removed from `Rank`: this test, the Feed's, the unknown
/// source's and the two web Releases' fail.
#[tokio::test]
async fn a_capture_nearer_the_target_loses_to_a_web_release_of_its_level() {
    let found = vec![offer("t", CAPTURE, 10), offer("t", WEB, 16)];
    let h = Harness::finding(found);
    let title_id = h.film().await;

    let list = h
        .call("release_list", json!({ "title_id": title_id }))
        .await;
    let best: Vec<&Value> = (list["releases"].as_array().unwrap().iter())
        .filter(|row| row["best"] == true)
        .map(|row| &row["name"])
        .collect();
    assert_eq!(best, [WEB], "the pick list: {list:#}");

    let explained = h
        .call(
            "release_explain",
            json!({
                "profile_id": "hd", "name": "Glass Orchard", "year": 2019, "running": "2h",
                "releases": [
                    { "name": CAPTURE, "bytes": 10 * GB },
                    { "name": WEB, "bytes": 16 * GB },
                ],
            }),
        )
        .await;
    let first = &explained["releases"][0];
    assert_eq!(first["name"], WEB, "release_explain: {explained:#}");
    assert!(
        first["why"].as_str().unwrap().ends_with(", not a capture"),
        "{first:#}"
    );
    assert_eq!(explained["releases"][1]["on_target"], true, "{explained:#}");

    assert_eq!(
        h.search(&title_id).await,
        (vec![WEB.into()], json!("capture"))
    );
}

/// A Feed bringing both takes the web Release too.
#[tokio::test]
async fn a_feed_takes_the_web_release_over_a_capture() {
    let tracker = FakeFeed::new(true);
    let h = Harness::new(&[("t", &tracker)]);
    let start = now();
    h.engine.follow(start).await;
    h.film().await;
    tracker.publish([offer("t", CAPTURE, 10), offer("t", WEB, 16)]);

    h.engine.follow(start + 60).await;
    h.engine.tick_at(start + 60).await.unwrap();
    let taken: Vec<String> = (h.world.client.added().into_iter())
        .map(|r| r.name)
        .collect();
    assert_eq!(taken, [WEB]);
}

/// Two web Releases still rank by their distance to the target, a capture on target beside
/// them.
#[tokio::test]
async fn two_web_releases_still_rank_by_size() {
    let near = "Glass.Orchard.2019.1080p.WEBRip.x264-C";
    let found = vec![
        offer("t", CAPTURE, 10),
        offer("t", WEB, 16),
        offer("t", near, 10),
    ];
    let h = Harness::finding(found);
    let title_id = h.film().await;
    assert_eq!(
        h.search(&title_id).await,
        (vec![near.into()], json!("on_target"))
    );
}

/// A capture is taken when it is the only acceptable Release: nothing is refused for its
/// source.
#[tokio::test]
async fn a_capture_is_taken_when_it_is_all_there_is() {
    let h = Harness::finding(vec![offer("t", CAPTURE, 10)]);
    let title_id = h.film().await;
    assert_eq!(
        h.search(&title_id).await,
        (vec![CAPTURE.into()], json!("only"))
    );
}

/// A name with no source read is not a capture: it beats one on target.
///
/// Mutation: `capture` reading `None` as a capture: the capture is taken on `on_target`.
#[tokio::test]
async fn an_unknown_source_is_not_a_capture() {
    let unknown = "Glass.Orchard.2019.1080p.x264-D";
    let h = Harness::finding(vec![offer("t", CAPTURE, 10), offer("t", unknown, 16)]);
    let title_id = h.film().await;
    assert_eq!(
        h.search(&title_id).await,
        (vec![unknown.into()], json!("capture"))
    );
}

/// Language and a preferred Tracker rank above the source.
///
/// Mutation: the capture rung moved above Preferred: the web Release is taken in the second
/// case.
#[tokio::test]
async fn language_and_a_preferred_tracker_still_outrank_the_source() {
    let alone = "Glass.Orchard.2019.1080p.HDTV.ENG.x264-A";
    let beside = "Glass.Orchard.2019.1080p.WEB-DL.ENG.HUN.x264-B";
    let h = Harness::finding(vec![offer("t", alone, 10), offer("t", beside, 16)]);
    let title_id = h.film().await;
    assert_eq!(
        h.search(&title_id).await,
        (vec![alone.into()], json!("language"))
    );

    let liked = Arc::new(FakeFeed {
        preferred_for: vec![PlacementRule {
            kind: Kind::Film,
            tags: Vec::new(),
        }],
        ..FakeFeed::default()
    });
    let general = Arc::new(FakeFeed::default());
    liked.find(vec![offer("liked", CAPTURE, 16)]);
    general.find(vec![offer("general", WEB, 10)]);
    let h = Harness::new(&[("liked", &liked), ("general", &general)]);
    let title_id = h.film().await;
    assert_eq!(
        h.search(&title_id).await,
        (vec![CAPTURE.into()], json!("preferred"))
    );
}

/// A file held as a capture on target is not bettered by a web Release on target: the band
/// rule reads no source.
///
/// Mutation: `CompiledProfile::upgrade` bettering a held capture with any other source.
#[tokio::test]
async fn a_held_capture_is_not_replaced_for_its_source_alone() {
    let h = Harness::finding(Vec::new());
    let explained = h
        .call(
            "release_explain",
            json!({
                "profile_id": "hd", "name": "Glass Orchard", "year": 2019, "running": "2h",
                "on_disk_name": "Glass.Orchard.2019.1080p.HDTV.x264-A.mkv", "on_disk": "10GB",
                "releases": [{ "name": WEB, "bytes": 10 * GB }],
            }),
        )
        .await;
    let upgrade = &explained["releases"][0]["upgrade"];
    assert_eq!(upgrade["better"], false, "{explained:#}");
    assert_eq!(upgrade["reason"], "on_target", "{explained:#}");
}
