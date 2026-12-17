//! BEHAVIORS.md 4.3 (#2253): in a Level that prefers HDR, HDR with a base layer ranks
//! before Dolby Vision alone, as one more step of the HDR line. Dolby Vision alone still
//! ranks before no HDR, and a held Dolby Vision-only file is not replaced for its base alone.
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

/// Dolby Vision alone: wrong colors on a screen without it.
const ALONE: &str = "Glass.Orchard.2019.2160p.WEB-DL.DV.x265-A";
/// Dolby Vision over an HDR10 base.
const OVER_BASE: &str = "Glass.Orchard.2019.2160p.WEB-DL.DV.HDR10.x265-B";
const HDR10: &str = "Glass.Orchard.2019.2160p.WEB-DL.HDR10.x265-C";
const SDR: &str = "Glass.Orchard.2019.2160p.WEB-DL.x265-D";

/// On target over two hours (16.2 to 19.8 GB).
const ON: u64 = 18;
/// Off target over two hours: 12 GB/h.
const OFF: u64 = 24;

/// `uhd` prefers HDR, `uhd_plain` does not; one 4K Level near 9 GB/h, chosen at once.
fn profiles() -> Profiles {
    let level = |prefer_hdr: bool| {
        json!({
            "levels": [{ "resolution": "2160p", "min": "4GB/h", "max": "45GB/h",
                         "target": "9GB/h", "prefer_hdr": prefer_hdr }],
            "choose_after": "0s",
        })
    };
    common::profiles(json!({ "uhd": level(true), "uhd_plain": level(false) }))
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

    async fn english(&self, title_id: &TitleId) {
        let id = title_id.clone();
        self.world
            .store
            .call(move |c| {
                tag::set(c, &id, &Tag::new("english").unwrap(), TagOrigin::Added)?;
                Ok(())
            })
            .await
            .unwrap();
    }

    /// The English film Glass Orchard under `profile`, two hours, missing and out.
    async fn film(&self, profile: &str) -> TitleId {
        let (want, part_id) = self
            .world
            .matched_film(
                "Glass Orchard",
                2019,
                profile,
                PartState::Missing,
                Some(120),
            )
            .await;
        self.english(&want.title.id).await;
        self.world
            .store
            .call(move |c| {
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

    /// `release_explain` under `uhd`: `releases` and `on_disk` as (name, GB).
    async fn explain(&self, on_disk: Option<(&str, u64)>, releases: &[(&str, u64)]) -> Value {
        let releases: Vec<Value> = (releases.iter())
            .map(|(name, gb)| json!({ "name": name, "bytes": gb * GB }))
            .collect();
        let mut input = json!({
            "profile_id": "uhd", "name": "Glass Orchard", "year": 2019, "running": "2h",
            "releases": releases,
        });
        if let Some((name, gb)) = on_disk {
            input["on_disk_name"] = json!(format!("{name}.mkv"));
            input["on_disk"] = json!(format!("{gb}GB"));
        }
        self.call("release_explain", input).await
    }
}

/// Dolby Vision over a base ranks before Dolby Vision alone at the same size, in the pick
/// list, `release_explain` and a search.
///
/// Mutation: the `HdrBase` rung removed from `Rank`: A, the lower Release id, is taken;
/// this test and the next three fail. `DecidedBy::HdrBase` worded as nothing: the `why`
/// lacks `, HDR base`.
#[tokio::test]
async fn dolby_vision_over_a_base_ranks_before_dolby_vision_alone() {
    let h = Harness::finding(vec![offer("t", ALONE, ON), offer("t", OVER_BASE, ON)]);
    let title_id = h.film("uhd").await;

    let list = h
        .call("release_list", json!({ "title_id": title_id }))
        .await;
    let best: Vec<&Value> = (list["releases"].as_array().unwrap().iter())
        .filter(|row| row["best"] == true)
        .map(|row| &row["name"])
        .collect();
    assert_eq!(best, [OVER_BASE], "the pick list: {list:#}");

    let explained = h.explain(None, &[(ALONE, ON), (OVER_BASE, ON)]).await;
    let first = &explained["releases"][0];
    assert_eq!(first["name"], OVER_BASE, "{explained:#}");
    assert!(
        first["why"].as_str().unwrap().ends_with(", HDR base"),
        "{first:#}"
    );

    assert_eq!(
        h.search(&title_id).await,
        (vec![OVER_BASE.into()], json!("hdr_base"))
    );
}

/// HDR10 off target ranks before Dolby Vision alone on target: the base is a step of the
/// HDR line, which comes before the size lines.
#[tokio::test]
async fn hdr10_off_target_ranks_before_dolby_vision_alone_on_target() {
    let h = Harness::finding(vec![offer("t", ALONE, ON), offer("t", HDR10, OFF)]);
    let title_id = h.film("uhd").await;
    assert_eq!(
        h.search(&title_id).await,
        (vec![HDR10.into()], json!("hdr_base"))
    );
}

/// A Feed bringing both takes the one with a base too.
#[tokio::test]
async fn a_feed_takes_hdr10_over_dolby_vision_alone() {
    let tracker = FakeFeed::new(true);
    let h = Harness::new(&[("t", &tracker)]);
    let start = now();
    h.engine.follow(start).await;
    h.film("uhd").await;
    tracker.publish([offer("t", ALONE, ON), offer("t", HDR10, ON)]);

    h.engine.follow(start + 60).await;
    h.engine.tick_at(start + 60).await.unwrap();
    let taken: Vec<String> = (h.world.client.added().into_iter())
        .map(|r| r.name)
        .collect();
    assert_eq!(taken, [HDR10]);
}

/// A 4K season: the pack with an HDR10 base is taken over the Dolby Vision-only pack on
/// target.
#[tokio::test]
async fn a_season_takes_the_pack_with_a_base_over_a_dolby_vision_only_pack() {
    let alone = "Cinder.Coast.S01.2160p.WEB-DL.DV.x265-A";
    let based = "Cinder.Coast.S01.2160p.WEB-DL.DV.HDR10.x265-B";
    // Three one-hour episodes: 27 GB is on target, 36 GB is not.
    let h = Harness::finding(vec![offer("t", alone, 27), offer("t", based, 36)]);
    let want = h
        .world
        .matched_show(
            "Cinder Coast",
            2021,
            "uhd",
            &[(1, 1), (1, 2), (1, 3)],
            Some(60),
        )
        .await;
    h.english(&want.title.id).await;
    assert_eq!(
        h.search(&want.title.id).await,
        (vec![based.into()], json!("hdr_base"))
    );
}

/// Dolby Vision alone still counts as HDR: it ranks before no HDR on target.
///
/// Mutation: `Fit::hdr_preferred` false for Dolby Vision alone: D is taken.
#[tokio::test]
async fn dolby_vision_alone_still_ranks_before_no_hdr() {
    let h = Harness::finding(vec![offer("t", ALONE, OFF), offer("t", SDR, ON)]);
    let title_id = h.film("uhd").await;
    assert_eq!(
        h.search(&title_id).await,
        (vec![ALONE.into()], json!("hdr"))
    );
}

/// A Level that does not prefer HDR reads no base either: the copy on target is taken.
///
/// Mutation: the `HdrBase` rung reading the base without `Fit::hdr_preferred`: C is taken.
#[tokio::test]
async fn a_level_without_prefer_hdr_reads_no_base() {
    let h = Harness::finding(vec![offer("t", ALONE, ON), offer("t", HDR10, OFF)]);
    let title_id = h.film("uhd_plain").await;
    assert_eq!(
        h.search(&title_id).await,
        (vec![ALONE.into()], json!("on_target"))
    );
}

/// The base never crosses a higher line: a preferred Tracker's Dolby Vision alone ranks
/// before another Tracker's HDR10.
///
/// Mutation: the `HdrBase` rung moved above Preferred: C is taken.
#[tokio::test]
async fn a_preferred_tracker_outranks_the_base() {
    let liked = Arc::new(FakeFeed {
        preferred_for: vec![PlacementRule {
            kind: Kind::Film,
            tags: Vec::new(),
        }],
        ..FakeFeed::default()
    });
    let general = Arc::new(FakeFeed::default());
    liked.find(vec![offer("liked", ALONE, ON)]);
    general.find(vec![offer("general", HDR10, ON)]);
    let h = Harness::new(&[("liked", &liked), ("general", &general)]);
    let title_id = h.film("uhd").await;
    assert_eq!(
        h.search(&title_id).await,
        (vec![ALONE.into()], json!("preferred"))
    );
}

/// A held Dolby Vision-only file is not replaced for its base alone: 2.6 replaces only a
/// better copy, and by 2.3 two HDR copies are judged by size. On target it is kept; off
/// target, an HDR10 copy no nearer the target does not replace it.
///
/// Mutation: `Fit::hdr_preferred` false for Dolby Vision alone: the held file lacks HDR and
/// HDR10 replaces it.
#[tokio::test]
async fn a_held_dolby_vision_only_file_is_not_replaced_for_its_base_alone() {
    let h = Harness::finding(Vec::new());
    for (held, offered) in [(ON, ON), (OFF, OFF)] {
        let explained = h.explain(Some((ALONE, held)), &[(HDR10, offered)]).await;
        let upgrade = &explained["releases"][0]["upgrade"];
        assert_eq!(upgrade["better"], false, "{held} GB: {explained:#}");
    }
}
