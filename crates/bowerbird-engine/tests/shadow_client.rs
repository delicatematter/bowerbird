//! Every path that could reach the download client in Shadow (invariant 7, #1437). Design
//! #1234: a stuck download added while Active is replaced under the same rule,
//! and its replacement is only recorded. A download added while Active finishes as in
//! Active, so a seeding rule or a cancel still removes it. Nothing new is ever added.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

mod common;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{UserId, WantId};
use bowerbird_core::plugin::{ClientDownloadId, DownloadFigures, DownloadFile, DownloadState};
use bowerbird_core::{CallContext, Caller, Mode, PartState, Release, RemoveWhen, SeedingRule};
use bowerbird_engine::{Engine, Plugins, SeedingRules};
use common::{World, now};
use serde_json::{Value, json};

const MINUTE: i64 = 60;
const HOUR: i64 = 3600;
const DAY: i64 = 24 * HOUR;
const GB: u64 = 1_000_000_000;

/// Best first under `up`.
const FIRST: &str = "Quillon.2019.1080p.WEB-DL-GROUP";
const SECOND: &str = "Quillon.2019.720p.WEB-DL-GROUP";

fn releases(names: &[&str]) -> Vec<Release> {
    (names.iter())
        .map(|name| Release {
            bytes: Some(4 * GB),
            ..common::release_from("tracker", name)
        })
        .collect()
}

fn profiles() -> Value {
    json!({"up": {
        "levels": [{ "resolution": "1080p" }, { "resolution": "720p" }],
        "choose_after": "0s",
    }})
}

fn fake(n: usize) -> ClientDownloadId {
    ClientDownloadId::new(format!("fake-{n}"))
}

struct Harness {
    world: World,
    feed: Arc<FakeFeed>,
    rules: Arc<SeedingRules>,
    engine: Engine,
    want_id: WantId,
    /// The paused clock's start, in Unix seconds; `at` is how far it has gone.
    start: i64,
    at: i64,
}

impl Harness {
    /// The missing film wanted in `mode`, its search finding `found`, run once.
    async fn wanted(mode: Mode, found: &[&str], rules: Arc<SeedingRules>) -> Self {
        let mut world = World::new();
        world.mode = mode;
        let feed = FakeFeed::finding(releases(found));
        let engine = Self::engine(&world, &feed, &rules);
        let (want, _) = world
            .matched_film("Quillon", 2019, "up", PartState::Missing, None)
            .await;
        let mut h = Self {
            world,
            feed,
            rules,
            engine,
            want_id: want.id,
            start: now(),
            at: 0,
        };
        h.rounds(2).await;
        h
    }

    /// [`Harness::wanted`] in Active: [`FIRST`] is added and downloading.
    async fn downloading(rules: Arc<SeedingRules>) -> Self {
        let h = Self::wanted(Mode::Active, &[FIRST, SECOND], rules).await;
        assert_eq!(h.added(), [FIRST], "added in Active");
        h
    }

    fn engine(world: &World, feed: &Arc<FakeFeed>, rules: &Arc<SeedingRules>) -> Engine {
        let plugins = Plugins {
            indexers: common::indexers(vec![("tracker", feed.clone())]),
            profiles: common::profiles(profiles()),
            seeding_rules: rules.clone(),
            ..world.plugins()
        };
        let library = world.library_config.clone();
        world.engine_as(world.mode, world.settings(), plugins, library)
    }

    /// A new Engine in `mode` over the same store; the client keeps what it holds.
    fn restart(&mut self, mode: Mode) {
        self.world.mode = mode;
        self.engine = Self::engine(&self.world, &self.feed, &self.rules);
    }

    /// `seconds` on, the paused clock with it, then one round.
    async fn after(&mut self, seconds: i64) {
        self.at += seconds;
        tokio::time::advance(Duration::from_secs(seconds.unsigned_abs())).await;
        let now = self.start + self.at;
        self.engine.pace_at(now).await;
        self.engine.tick_at(now).await.unwrap();
    }

    /// `count` rounds a minute apart.
    async fn rounds(&mut self, count: usize) {
        for _ in 0..count {
            self.after(MINUTE).await;
        }
    }

    fn added(&self) -> Vec<String> {
        (self.world.client.added().into_iter())
            .map(|release| release.name)
            .collect()
    }

    fn fetched(&self) -> Vec<String> {
        self.feed.fetched.lock().unwrap().clone()
    }

    /// The first Download downloading, `bytes_done` of 4 GB in.
    fn downloading_at(&self, bytes_done: u64) {
        let figures = DownloadFigures {
            bytes: Some(4 * GB),
            bytes_done: Some(bytes_done),
            ..DownloadFigures::default()
        };
        (self.world.client).set_status(&fake(1), DownloadState::Downloading, 0.0, figures);
    }

    /// Each logged Event named `name`: its payload's `field`, oldest first.
    async fn logged(&self, name: &'static str, field: &'static str) -> Vec<String> {
        self.world
            .store
            .call(move |c| {
                let mut statement = c.prepare(
                    "SELECT json_extract(payload, '$.' || ?2) FROM event WHERE name = ?1
                     ORDER BY seq",
                )?;
                let rows = statement.query_map([name, field], |r| r.get::<_, String>(0))?;
                Ok(rows.collect::<Result<Vec<_>, _>>()?)
            })
            .await
            .unwrap()
    }

    /// Each recorded Shadow choice's Release name, oldest first.
    async fn choices(&self) -> Vec<String> {
        self.logged("release_shadowed", "release_name").await
    }

    async fn call(&self, name: &str, input: Value) -> Value {
        self.try_call(name, input).await.unwrap()
    }

    /// [`Harness::call`]'s answer, or its refusal's message.
    async fn try_call(&self, name: &str, input: Value) -> Result<Value, String> {
        let profiles = common::profiles(profiles());
        let registry = self.world.registry_with(&profiles, &self.engine);
        let caller = Caller::User(UserId::generate());
        let answer = registry.call(CallContext { caller }, name, input).await;
        answer.map_err(|error| error.message.clone())
    }

    /// The Release names of the Want's running Jobs.
    async fn running(&self) -> Vec<String> {
        let input = json!({ "want_id": self.want_id, "state": "running" });
        let listed = self.call("job_list", input).await;
        (listed["items"].as_array().unwrap().iter())
            .map(|job| job["release_name"].as_str().unwrap_or_default().to_owned())
            .collect()
    }

    async fn state(&self) -> Value {
        let got = self
            .call("want_get", json!({ "want_id": self.want_id }))
            .await;
        got["want"]["state"].clone()
    }
}

/// A download added while Active that never starts is replaced in Shadow once
/// another Release is known, as in Active. The stuck one is removed and refused; its
/// replacement is recorded and never added. Back in Active the replacement is added once.
#[tokio::test(start_paused = true)]
async fn a_stuck_download_from_active_is_replaced_in_shadow_by_a_recorded_choice() {
    let unmanaged = common::fixed(SeedingRule::UNMANAGED);
    let mut h = Harness::downloading(unmanaged).await;
    h.downloading_at(0);
    h.rounds(1).await;
    h.after(2 * HOUR).await;

    // How long it has been stuck survives the restart.
    h.restart(Mode::Shadow);
    h.after(21 * HOUR).await;
    let replaced = h.logged("download_replaced", "replacement").await;
    assert!(
        replaced.is_empty(),
        "not yet stuck 24 h at 23 h, counting the 2 h before the restart: {replaced:?}"
    );
    h.after(HOUR).await;
    h.rounds(3).await;
    assert_eq!(
        h.logged("download_replaced", "replacement").await,
        [SECOND],
        "replaced under the same rule"
    );
    assert_eq!(h.world.client.removed(), [fake(1)], "the stuck one goes");
    assert_eq!(h.choices().await, [SECOND], "the replacement is recorded");
    assert_eq!(h.added(), [FIRST], "nothing added in Shadow");
    assert_eq!(h.fetched(), [FIRST], "nothing fetched in Shadow");
    assert_eq!(h.state().await, "missing");
    h.after(DAY).await;
    h.rounds(10).await;
    assert_eq!(h.choices().await, [SECOND], "recorded once");
    assert_eq!(h.added(), [FIRST]);

    h.restart(Mode::Active);
    h.rounds(5).await;
    assert_eq!(h.added(), [FIRST, SECOND], "added once back in Active");
    h.after(HOUR).await;
    h.rounds(10).await;
    assert_eq!(h.added(), [FIRST, SECOND]);
    assert_eq!(h.world.client.removed(), [fake(1)]);
}

/// A download added while Active that vanishes in Shadow is refused, and the next Release
/// is tried at once, as in Active: that try is recorded, not added.
#[tokio::test(start_paused = true)]
async fn a_download_from_active_that_vanishes_in_shadow_has_its_next_try_recorded() {
    let mut h = Harness::downloading(common::fixed(SeedingRule::UNMANAGED)).await;
    h.downloading_at(GB);
    h.rounds(1).await;

    h.restart(Mode::Shadow);
    h.world.client.forget(&fake(1));
    h.rounds(4).await;
    assert_eq!(h.logged("release_refused", "release_name").await, [FIRST]);
    assert_eq!(h.choices().await, [SECOND]);
    assert_eq!(h.added(), [FIRST]);
    assert_eq!(h.fetched(), [FIRST]);
    assert_eq!(h.state().await, "missing");
}

/// Canceling a Want in Shadow: a Shadow choice has no download, so the client is not asked;
/// a download added while Active is removed at once, unfinished, as in Active.
#[tokio::test(start_paused = true)]
async fn a_cancel_in_shadow_removes_only_a_download_added_while_active() {
    let unmanaged = || common::fixed(SeedingRule::UNMANAGED);
    let mut chosen = Harness::wanted(Mode::Shadow, &[FIRST, SECOND], unmanaged()).await;
    assert_eq!(chosen.choices().await, [FIRST]);
    let mut downloading = Harness::downloading(unmanaged()).await;
    downloading.restart(Mode::Shadow);

    let cases = [
        (&mut chosen, vec![], vec![]),
        (&mut downloading, vec![FIRST], vec![fake(1)]),
    ];
    for (h, added, removed) in cases {
        h.call("want_cancel", json!({ "want_id": h.want_id })).await;
        h.rounds(3).await;
        assert_eq!(h.state().await, "canceled");
        assert_eq!(h.world.client.removed(), removed);
        assert_eq!(h.added(), added, "nothing added in Shadow");
    }
}

/// A download added and placed while Active seeds out by its Tracker's rule in Shadow, as
/// in Active. The placed file stays.
#[tokio::test(start_paused = true)]
async fn a_download_from_active_seeds_out_in_shadow_and_its_file_stays() {
    let rule = common::managed(None, Some(3), RemoveWhen::Any);
    let mut h = Harness::downloading(common::fixed(rule)).await;
    let path = PathBuf::from("/downloads/Quillon/quillon.mkv");
    let file = DownloadFile {
        path,
        bytes: 4 * GB,
    };
    h.world.client.complete(&fake(1), vec![file]);
    h.rounds(2).await;
    let placed = h.world.live().await;
    assert_eq!(placed.len(), 1, "placed in Active");

    h.restart(Mode::Shadow);
    h.after(2 * DAY).await;
    assert_eq!(h.world.client.removed(), [], "2 of 3 days");
    h.after(DAY).await;
    assert_eq!(h.world.client.removed(), [fake(1)], "seed time met");
    assert_eq!(h.world.live().await, placed);
    assert_eq!(h.added(), [FIRST]);
}

/// A Release a person picks in Shadow is recorded as a Shadow choice.
#[tokio::test(start_paused = true)]
async fn a_release_picked_in_shadow_is_recorded_as_a_shadow_choice() {
    let mut h = Harness::wanted(Mode::Shadow, &[], common::fixed(SeedingRule::UNMANAGED)).await;
    h.feed.find(releases(&[FIRST, SECOND]));
    let input = json!({ "want_id": h.want_id, "release_name": SECOND });
    h.call("want_search", input).await;
    h.rounds(3).await;
    assert_eq!(h.choices().await, [SECOND]);
    assert_eq!(h.added(), Vec::<String>::new());
    assert_eq!(h.fetched(), Vec::<String>::new());
}

/// #2866: a film held by a waiting Shadow choice reads Shadowed
/// as its last search, and Pick Release lists its Releases with the choice marked Shadowed.
/// The choice cannot be picked again; another pick is recorded in its place, with nothing
/// added or removed.
#[tokio::test(start_paused = true)]
async fn a_pick_over_a_waiting_shadow_choice_is_recorded_in_its_place() {
    let mut h = Harness::wanted(
        Mode::Shadow,
        &[FIRST, SECOND],
        common::fixed(SeedingRule::UNMANAGED),
    )
    .await;
    assert_eq!(h.choices().await, [FIRST]);
    let want = h.call("want_get", json!({ "want_id": h.want_id })).await;
    assert_eq!(want["want"]["last_attempt"]["outcome"], "shadowed");
    let title_id = want["want"]["title"]["id"].clone();

    let listed = h
        .call("release_list", json!({ "title_id": title_id }))
        .await;
    assert_eq!(
        listed["running_release"],
        Value::Null,
        "a Take asks nothing first"
    );
    // #3079: the Shadow choice's row reads as the recommended one, never Shadowed.
    let rows: Vec<(&str, &Value, &Value, &Value)> = (listed["releases"].as_array().unwrap().iter())
        .map(|row| {
            (
                row["name"].as_str().unwrap(),
                &row["ruled_out"],
                &row["best"],
                &row["pickable"],
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            (FIRST, &Value::Null, &json!(true), &json!(false)),
            (SECOND, &Value::Null, &json!(false), &json!(true)),
        ]
    );

    let again = json!({ "want_id": h.want_id, "release_name": FIRST });
    let refused = h.try_call("want_search", again).await.unwrap_err();
    assert!(refused.contains("already chosen"), "{refused}");

    let other = json!({ "want_id": h.want_id, "release_name": SECOND });
    h.call("want_search", other).await;
    h.rounds(3).await;
    assert_eq!(h.choices().await, [FIRST, SECOND]);
    assert_eq!(h.running().await, [SECOND], "the old choice is gone");
    assert_eq!(h.state().await, "missing");
    assert_eq!(h.added(), Vec::<String>::new());
    assert_eq!(h.fetched(), Vec::<String>::new());
    assert_eq!(h.world.client.removed(), []);
}

/// The `missing_search` Schedule in Shadow: what it finds is recorded, not added.
#[tokio::test(start_paused = true)]
async fn the_missing_search_in_shadow_records_what_it_finds() {
    let mut h = Harness::wanted(Mode::Shadow, &[], common::fixed(SeedingRule::UNMANAGED)).await;
    assert_eq!(h.choices().await, Vec::<String>::new());
    h.feed.find(releases(&[FIRST, SECOND]));
    h.after(DAY).await;
    let since = h.start + h.at;
    h.engine.search_missing(since, true).await.unwrap();
    h.rounds(3).await;
    assert_eq!(h.choices().await, [FIRST]);
    assert_eq!(h.added(), Vec::<String>::new());
    assert_eq!(h.fetched(), Vec::<String>::new());
}
