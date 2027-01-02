//! Every path that could reach the download client in Shadow (invariant 7).
//! A stuck download added while Active is given up on under the same rule,
//! and its replacement is only recorded. A download added while Active finishes as in
//! Active, so a seeding rule or a cancel still removes it. Nothing new is ever added.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use crate::common;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{TitleId, WantId};
use bowerbird_core::plugin::{
    ClientDownloadId, DownloadFigures, DownloadFile, DownloadState, ShowStatus,
};
use bowerbird_core::{Mode, PartState, Release, RemoveWhen, SeedingRule};
use bowerbird_engine::SeedingRules;
use common::{GB, Rig, World, levels, now, release_gb};
use serde_json::{Value, json};

const MINUTE: i64 = 60;
const HOUR: i64 = 3600;
const DAY: i64 = 24 * HOUR;

/// Best first under `up`.
const FIRST: &str = "Quillon.2019.1080p.WEB-DL-GROUP";
const SECOND: &str = "Quillon.2019.720p.WEB-DL-GROUP";

fn releases(names: &[&str]) -> Vec<Release> {
    names.iter().map(|name| release_gb(name, 4)).collect()
}

const NOTHING: [String; 0] = [];

fn fake(n: usize) -> ClientDownloadId {
    ClientDownloadId::new(format!("fake-{n}"))
}

struct Harness {
    rig: Rig,
    feed: Arc<FakeFeed>,
    want_id: WantId,
    title_id: TitleId,
    /// The paused clock's start, in Unix seconds; `at` is how far it has gone.
    start: i64,
    at: i64,
}

impl std::ops::Deref for Harness {
    type Target = Rig;

    fn deref(&self) -> &Rig {
        &self.rig
    }
}

impl Harness {
    /// The missing film wanted in `mode`, its search finding `found`, run once.
    async fn wanted(mode: Mode, found: &[&str], rules: Arc<SeedingRules>) -> Self {
        let mut world = World::new();
        world.mode = mode;
        let feed = FakeFeed::finding(releases(found));
        let profiles = json!({ "up": levels(&["1080p", "720p"]) });
        let rig = Rig::with(world, profiles, |plugins| {
            plugins.trackers = common::trackers(vec![("tracker", feed.clone())]);
            plugins.seeding_rules = rules;
        });
        let world = &rig.world;
        let (want, _) = world
            .matched_film("Quillon", 2019, "up", PartState::Missing, None)
            .await;
        let mut h = Self {
            rig,
            feed,
            want_id: want.id,
            title_id: want.title.id,
            start: now(),
            at: 0,
        };
        h.rounds(2).await;
        h
    }

    /// [`Harness::wanted`] in Active: [`FIRST`] is added and downloading.
    async fn downloading(rules: Arc<SeedingRules>) -> Self {
        let h = Self::wanted(Mode::Active, &[FIRST, SECOND], rules).await;
        assert_eq!(h.taken(), [FIRST], "added in active");
        h
    }

    /// A new Engine in `mode` over the same store; the client keeps what it holds.
    fn restart(&mut self, mode: Mode) {
        self.rig.world.mode = mode;
        self.rig.restart();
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
        self.logged("title.shadow_matched", "release_name").await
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
            .call("title_read", json!({ "want_id": self.want_id }))
            .await;
        got["want"]["state"].clone()
    }
}

/// A download added while Active that never starts is given up on in Shadow, as in
/// Active. The stuck one is removed and refused; the next Release is recorded and never added.
/// Back in Active that one is added once.
#[tokio::test(start_paused = true)]
async fn a_stuck_download_from_active_has_its_next_try_recorded_in_shadow() {
    let unmanaged = common::fixed(SeedingRule::UNMANAGED);
    let mut h = Harness::downloading(unmanaged).await;
    h.downloading_at(0);
    h.rounds(1).await;
    let check = async |h: &Harness| h.engine.give_up_stuck().await.unwrap();
    assert_eq!(check(&h).await, Some(0));
    h.after(DAY).await;
    assert_eq!(check(&h).await, Some(0), "1 day");

    // The days counted survive the restart; its clock starts at the wall clock, which stood still.
    h.restart(Mode::Shadow);
    h.after(DAY + HOUR).await;
    for day in 2..7 {
        h.after(DAY).await;
        assert_eq!(check(&h).await, Some(0), "{day} days");
    }
    h.after(DAY).await;
    assert_eq!(check(&h).await, Some(1), "7 days");
    h.rounds(3).await;
    assert_eq!(h.logged("title.refused", "release_name").await, [FIRST]);
    assert_eq!(h.world.client.removed(), [fake(1)], "the stuck one goes");
    assert_eq!(h.choices().await, [SECOND], "the next try is recorded");
    assert_eq!(h.taken(), [FIRST], "nothing added in shadow");
    assert_eq!(h.fetched(), [FIRST], "nothing fetched in shadow");
    assert_eq!(h.state().await, "missing");
    h.after(DAY).await;
    h.rounds(10).await;
    assert_eq!(h.choices().await, [SECOND], "recorded once");
    assert_eq!(h.taken(), [FIRST], "a day on in shadow");

    h.restart(Mode::Active);
    h.rounds(1).await;
    h.engine.run_tasks().await;
    h.rounds(5).await;
    assert_eq!(h.taken(), [FIRST, SECOND], "added once back in active");
    h.after(HOUR).await;
    h.rounds(10).await;
    assert_eq!(h.taken(), [FIRST, SECOND], "an hour on in active");
    assert_eq!(h.world.client.removed(), [fake(1)], "an hour on in active");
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
    assert_eq!(h.logged("title.refused", "release_name").await, [FIRST]);
    assert_eq!(h.choices().await, [SECOND]);
    assert_eq!(h.taken(), [FIRST]);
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
        h.call("title_cancel", json!({ "title_id": h.title_id }))
            .await;
        h.rounds(3).await;
        assert_eq!(h.state().await, "canceled");
        assert_eq!(h.world.client.removed(), removed);
        assert_eq!(h.taken(), added, "nothing added in shadow");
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
    assert_eq!(placed.len(), 1, "placed in active");

    h.restart(Mode::Shadow);
    h.after(2 * DAY).await;
    assert_eq!(h.world.client.removed(), [], "2 of 3 days");
    h.after(DAY).await;
    assert_eq!(h.world.client.removed(), [fake(1)], "seed time met");
    assert_eq!(h.world.live().await, placed);
    assert_eq!(h.taken(), [FIRST]);
}

/// What a later search finds in Shadow, a person's pick or their search, is
/// recorded as a Shadow choice, not added.
#[tokio::test(start_paused = true)]
async fn what_a_search_in_shadow_takes_is_recorded_not_added() {
    for (case, chosen) in [("a person's pick", SECOND), ("a person's search", FIRST)] {
        let mut h = Harness::wanted(Mode::Shadow, &[], common::fixed(SeedingRule::UNMANAGED)).await;
        assert_eq!(h.choices().await, NOTHING, "{case}: nothing found at first");
        h.feed.find(releases(&[FIRST, SECOND]));
        if chosen == SECOND {
            let input = json!({ "title_id": h.title_id, "release_name": SECOND });
            h.call("title_set_pick", input).await;
        } else {
            h.call("title_search", json!({ "title_id": h.title_id }))
                .await;
        }
        h.rounds(3).await;
        assert_eq!(h.choices().await, [chosen], "{case}");
        assert_eq!(h.taken(), NOTHING, "{case}");
        assert_eq!(h.fetched(), NOTHING, "{case}");
    }
}

/// A film held by a waiting Shadow choice reads Shadowed
/// as its last search, and Choose lists its Releases as with nothing downloading. Any of
/// them can be picked, the choice too, and is recorded in its place, with nothing added or
/// removed.
#[tokio::test(start_paused = true)]
async fn a_pick_over_a_waiting_shadow_choice_is_recorded_in_its_place() {
    let mut h = Harness::wanted(
        Mode::Shadow,
        &[FIRST, SECOND],
        common::fixed(SeedingRule::UNMANAGED),
    )
    .await;
    assert_eq!(h.choices().await, [FIRST]);
    let want = h.call("title_read", json!({ "want_id": h.want_id })).await;
    assert_eq!(want["want"]["last_attempt"]["outcome"], "shadowed");
    let title_id = want["want"]["title"]["id"].clone();

    let listed = h
        .call("title_list_releases", json!({ "title_id": title_id }))
        .await;
    assert_eq!(
        listed["running_release"],
        Value::Null,
        "a Take asks nothing first"
    );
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
            (FIRST, &Value::Null, &json!(true), &json!(true)),
            (SECOND, &Value::Null, &json!(false), &json!(true)),
        ]
    );

    for (name, choices) in [
        (FIRST, vec![FIRST, FIRST]),
        (SECOND, vec![FIRST, FIRST, SECOND]),
    ] {
        let pick = json!({ "title_id": h.title_id, "release_name": name });
        h.call("title_set_pick", pick).await;
        h.rounds(3).await;
        assert_eq!(h.choices().await, choices, "{name}");
        assert_eq!(h.running().await, [name], "the old choice is gone");
        let input = json!({ "want_id": h.want_id, "state": "running" });
        let jobs = h.call("job_list", input).await;
        assert_eq!(jobs["items"][0]["picked"], true, "{name}: the person's");
    }
    assert_eq!(h.state().await, "missing");
    assert_eq!(h.taken(), NOTHING);
    assert_eq!(h.fetched(), NOTHING);
    assert_eq!(h.world.client.removed(), []);
}

/// A choice for each episode holds the season together: its pack is still listed and taken.
#[tokio::test(start_paused = true)]
async fn a_season_pack_is_picked_over_a_shadow_choice_for_each_episode() {
    const PACK: &str = "Marrow.S01.1080p.WEB-DL-GROUP";
    let episodes = [
        "Marrow.S01E01.1080p.WEB-DL-GROUP",
        "Marrow.S01E02.1080p.WEB-DL-GROUP",
    ];
    let mut world = World::new();
    world.mode = Mode::Shadow;
    let feed = FakeFeed::finding(releases(&episodes));
    let profiles = json!({ "up": levels(&["1080p", "720p"]) });
    let rig = Rig::with(world, profiles, |plugins| {
        plugins.trackers = common::trackers(vec![("tracker", feed.clone())]);
    });
    let aired = [(1, 1, "2020-01-01"), (1, 2, "2020-01-08")];
    let show = common::show("Marrow", 870_001, ShowStatus::Ended, &aired);
    let title = rig.wanted_show(&show, "up").await;
    let running = async || {
        let input = json!({ "title_id": title, "state": "running" });
        let jobs = rig.call("job_list", input).await;
        let mut names: Vec<String> = (jobs["items"].as_array().unwrap().iter())
            .map(|job| job["release_name"].as_str().unwrap_or_default().to_owned())
            .collect();
        names.sort();
        names
    };
    rig.call("title_search", json!({ "title_id": title })).await;
    for minute in 1..=5 {
        tokio::time::advance(Duration::from_secs(60)).await;
        rig.engine.tick_at(now() + minute * MINUTE).await.unwrap();
    }
    assert_eq!(running().await, episodes, "a choice each");

    feed.find(releases(&[PACK]));
    let listed = rig
        .call(
            "title_list_releases",
            json!({ "title_id": title, "season": 1 }),
        )
        .await;
    let row = &listed["releases"][0];
    assert_eq!(
        (&row["name"], &row["pickable"]),
        (&json!(PACK), &json!(true)),
        "{listed}"
    );
    let pick = json!({ "title_id": title, "release_name": PACK });
    rig.call("title_set_pick", pick).await;
    assert_eq!(running().await, [PACK]);
}
