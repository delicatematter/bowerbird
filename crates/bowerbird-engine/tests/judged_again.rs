//! #2542: a waiting Shadow choice is judged again, from the Releases it was judged from and
//! with no Tracker call, when its Profile or the held file's stored facts change, and once at
//! each start. The new verdict replaces the old.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

mod common;

use std::collections::BTreeMap;
use std::sync::Arc;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{PartId, ProfileId, UserId};
use bowerbird_core::{CallContext, Caller, Mode, PartState, Profile, Release};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_rules::Profiles;
use common::{World, now};
use serde_json::{Value, json};
use tokio::sync::watch;

const MINUTE: i64 = 60;
const GB: u64 = 1_000_000_000;

type Saved = Arc<BTreeMap<ProfileId, Profile>>;

struct Harness {
    world: World,
    tracker: Arc<FakeFeed>,
    /// Sends a saved Profile, as a Config save does.
    save: watch::Sender<Saved>,
    profiles: Profiles,
    engine: Engine,
}

impl std::ops::Deref for Harness {
    type Target = World;

    fn deref(&self) -> &World {
        &self.world
    }
}

impl Harness {
    /// Shadow, no download client, `profiles` by id.
    fn shadow(profiles: Value) -> Self {
        let world = World::new();
        let (save, read) = watch::channel(parse(profiles));
        let profiles = Profiles::new(read);
        let engine = world.engine(world.settings(), world.plugins());
        let mut h = Self {
            world,
            tracker: FakeFeed::new(true),
            save,
            profiles,
            engine,
        };
        h.restart();
        h
    }

    /// A fresh Engine over the same store: a new build's first start.
    fn restart(&mut self) {
        let plugins = Plugins {
            indexers: common::indexers(vec![("tracker", self.tracker.clone())]),
            profiles: self.profiles.clone(),
            download_client: Arc::new(|| None),
            ..self.world.plugins()
        };
        let library = self.world.library_config.clone();
        self.engine = self
            .world
            .engine_as(Mode::Shadow, self.world.settings(), plugins, library);
    }

    fn saved(&self, profiles: Value) {
        self.save.send_replace(parse(profiles));
    }

    async fn run(&self, now: i64) {
        self.engine.follow(now).await;
        self.engine.pace_at(now).await;
        self.engine.tick_at(now).await.unwrap();
    }

    /// A film of two hours under `profile`, holding `quality` of `gb` GB.
    async fn held_film(&self, profile: &str, quality: Value, gb: u64) -> PartId {
        let (_, part_id) = self
            .matched_film(
                "Lark Meadow",
                2021,
                profile,
                PartState::Available,
                Some(120),
            )
            .await;
        let id = part_id.clone();
        self.store
            .call(move |c| {
                let path = "Lark Meadow (2021)/Lark Meadow (2021).mkv";
                common::hold(c, &id, "films", path, gb * GB, &quality.to_string())
            })
            .await
            .unwrap();
        part_id
    }

    /// The Feed brings `name` of `gb` GB; the rounds that choose it.
    async fn chosen(&self, name: &str, gb: u64, at: i64) {
        let release = Release {
            bytes: Some(gb * GB),
            ..common::release_from("tracker", name)
        };
        self.tracker.publish(vec![release.clone()]);
        self.tracker.find(vec![release]);
        self.run(at).await;
        self.run(at + MINUTE).await;
        assert_eq!(self.shadowed().await, [name], "the choice");
    }

    /// Every `release_shadowed`'s Release, oldest first.
    async fn shadowed(&self) -> Vec<String> {
        self.store
            .call(|c| {
                let mut statement = c.prepare(
                    "SELECT json_extract(payload, '$.release_name') FROM event
                     WHERE name = 'release_shadowed' ORDER BY seq",
                )?;
                let rows = statement.query_map([], |r| r.get::<_, String>(0))?;
                Ok(rows.collect::<Result<Vec<_>, _>>()?)
            })
            .await
            .unwrap()
    }

    async fn call(&self, name: &str, input: Value) -> Value {
        let registry = self.registry_with(&self.profiles, &self.engine);
        let caller = Caller::User(UserId::generate());
        registry
            .call(CallContext { caller }, name, input)
            .await
            .unwrap()
    }

    /// The newest Job: the first search, before the Feed, found nothing.
    async fn chosen_job(&self) -> Value {
        let job_id: String = self
            .store
            .call(|c| Ok(c.query_row("SELECT id FROM job ORDER BY id DESC", [], |r| r.get(0))?))
            .await
            .unwrap();
        self.call("job_get", json!({ "job_id": job_id })).await
    }

    /// The `rule chain` steps about `name`, oldest first.
    async fn judged(&self, name: &str) -> Vec<Value> {
        let job = self.chosen_job().await;
        (job["steps"].as_array().unwrap().iter())
            .filter(|step| step["step"] == "rule chain" && step["release_name"] == name)
            .cloned()
            .collect()
    }
}

fn parse(profiles: Value) -> Saved {
    Arc::new(serde_json::from_value(profiles).unwrap())
}

const UHD: &str = "Lark.Meadow.2021.2160p.WEB-DL-GRP";

/// 2160p, else 1080p; `first` names which comes first.
fn uhd(first: &str, second: &str) -> Value {
    json!({"uhd": {"levels": [{"resolution": first}, {"resolution": second}],
                   "choose_after": "0s"}})
}

/// A 2160p upgrade of a held 1080p film waits; the Profile is saved with 1080p first. Judged
/// again, the held file is better: the choice ends with no Tracker asked, and the film reads
/// held, not Shadowed.
///
/// Mutation: `shadow_waits`'s `stale` always false: the choice stands.
#[tokio::test(start_paused = true)]
async fn a_saved_profile_that_rates_the_held_file_higher_ends_the_shadow_choice() {
    let h = Harness::shadow(uhd("2160p", "1080p"));
    let quality = json!({"source": "web_dl", "resolution": "1080p"});
    h.held_film("uhd", quality, 5).await;
    let start = now();
    h.run(start).await;
    h.chosen(UHD, 20, start + MINUTE).await;
    let searches = h.tracker.searches();

    h.saved(uhd("1080p", "2160p"));
    h.run(start + 10 * MINUTE).await;
    let job = h.chosen_job().await;
    assert_eq!(job["job"]["state"], "canceled", "{job}");
    let steps = job["steps"].as_array().unwrap();
    let last = steps.last().unwrap();
    assert_eq!(
        (&last["step"], &last["reason"]),
        (&json!("shadow"), &json!("judged again: not taken"))
    );
    let judged = h.judged(UHD).await;
    assert_eq!(judged.last().unwrap()["outcome"], "rejected", "{judged:?}");
    let want_id = job["job"]["want_id"].clone();
    let got = h.call("want_get", json!({ "want_id": want_id })).await;
    assert_eq!(got["want"]["progress"]["shadowed"], 0, "{got}");
    assert_eq!(got["want"]["progress"]["available"], 1);

    for round in 1..5 {
        h.run(start + (10 + round) * MINUTE).await;
    }
    assert_eq!(h.tracker.searches(), searches, "no Tracker asked");
    assert_eq!(h.shadowed().await, [UHD], "nothing chosen again");
}

/// 4K of 4 to 45 GB/h near 9, HDR preferred: a two-hour film is on target at 16.2 to 19.8 GB.
fn hdr() -> Value {
    json!({"hdr": {"levels": [{"resolution": "2160p", "min": "4GB/h", "max": "45GB/h",
                               "target": "9GB/h", "prefer_hdr": true}],
                   "choose_after": "0s"}})
}

const HDR: &str = "Lark.Meadow.2021.2160p.WEB-DL.HDR10.x265-GRP";

/// A held 2160p file of 30 GB, its HDR not known: scored from its name, 833, an HDR copy on
/// target, 1200, is chosen. A scan then reads HDR10 from its headers: judged again, the held
/// side scores 1033 and the choice stands.
///
/// Mutation: the held files left out of `JudgedFrom`: the step still reads 833.
#[tokio::test(start_paused = true)]
async fn a_held_file_read_as_hdr10_is_scored_again_under_the_waiting_choice() {
    let h = Harness::shadow(hdr());
    let quality = json!({"source": "web_dl", "resolution": "2160p"});
    h.held_film("hdr", quality, 30).await;
    let start = now();
    h.run(start).await;
    h.chosen(HDR, 18, start + MINUTE).await;
    let compared = |judged: &[Value]| -> Vec<(Value, Value)> {
        (judged.last().unwrap()["detail"]["compared"]
            .as_array()
            .unwrap()
            .iter())
        .map(|compared| {
            let held = compared["held"]["score"]["total"].clone();
            (compared["reason"].clone(), held)
        })
        .collect()
    };
    let first = compared(&h.judged(HDR).await);
    assert_eq!(first, [(json!("score_up"), json!(833))]);

    h.store
        .call(|c| {
            c.execute(
                "UPDATE media_file SET body = json_set(body, '$.quality.hdr', 'hdr10',
                     '$.headers_read', json_object('version', '0.1.0', 'color_stated', json('true')))",
                [],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    h.run(start + 10 * MINUTE).await;
    let judged = h.judged(HDR).await;
    let again = compared(&judged);
    assert_eq!(again, [(json!("score_up"), json!(1033))], "{judged:?}");
    assert_eq!(judged.last().unwrap()["outcome"], "accepted");
    let job = h.chosen_job().await;
    assert_eq!(job["job"]["stage"], "fetch", "the choice stands: {job}");
    assert_eq!(job["job"]["state"], "running");
    assert_eq!(h.shadowed().await, [HDR], "recorded once");
}

/// A choice whose step an earlier build stored without a Comparison is judged again at the
/// next start, which writes it with one. A start after that writes nothing.
///
/// Mutations: `shadow_waits`'s `same` always true: the step keeps no Comparison; always
/// false: the third start writes another step.
#[tokio::test(start_paused = true)]
async fn a_step_stored_without_a_comparison_is_judged_again_at_start() {
    let mut h = Harness::shadow(uhd("2160p", "1080p"));
    let quality = json!({"source": "web_dl", "resolution": "1080p"});
    h.held_film("uhd", quality, 5).await;
    let start = now();
    h.run(start).await;
    h.chosen(UHD, 20, start + MINUTE).await;
    h.store
        .call(|c| {
            c.execute(
                "UPDATE step_result SET body = json_remove(body, '$.detail.compared')",
                [],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    // Not judged again without a change in this process.
    h.run(start + 5 * MINUTE).await;
    let before = h.judged(UHD).await;
    assert_eq!(before.last().unwrap()["detail"].get("compared"), None);

    h.restart();
    h.run(start + 10 * MINUTE).await;
    let judged = h.judged(UHD).await;
    assert_eq!(judged.len(), before.len() + 1, "{judged:?}");
    let compared = &judged.last().unwrap()["detail"]["compared"];
    assert_eq!(compared[0]["reason"], "level_up", "{compared}");

    h.restart();
    h.run(start + 15 * MINUTE).await;
    assert_eq!(h.judged(UHD).await.len(), judged.len(), "nothing new");
    let job = h.chosen_job().await;
    assert_eq!(job["job"]["stage"], "fetch", "{job}");
    assert_eq!(h.shadowed().await, [UHD]);
}
