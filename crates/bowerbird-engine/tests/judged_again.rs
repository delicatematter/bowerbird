//! A waiting Shadow choice is judged again, from the Releases it was judged from and
//! with no Tracker call, when its Profile or the held file's stored facts change, and once at
//! each start. The new verdict replaces the old.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use crate::common;

use std::collections::BTreeMap;
use std::ops::Deref;
use std::sync::Arc;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::ProfileId;
use bowerbird_core::{Mode, PartState, Profile};
use bowerbird_profiles::Profiles;
use common::{GB, Rig, World, now, release_gb};
use serde_json::{Value, json};
use tokio::sync::watch;

const MINUTE: i64 = 60;

type Saved = Arc<BTreeMap<ProfileId, Profile>>;

struct Harness {
    rig: Rig,
    tracker: Arc<FakeFeed>,
    /// Sends a saved Profile, as a Config save does.
    save: watch::Sender<Saved>,
}

impl Deref for Harness {
    type Target = Rig;

    fn deref(&self) -> &Rig {
        &self.rig
    }
}

impl Harness {
    /// Shadow, no download client, `profiles` by id.
    fn shadow(profiles: Value) -> Self {
        let mut world = World::new();
        world.mode = Mode::Shadow;
        let (save, read) = watch::channel(parse(profiles));
        let profiles = Profiles::new(read).with_scoring(Arc::new(common::examples_scoring));
        let tracker = FakeFeed::new(true);
        let mut rig = Rig::with(world, json!({}), |plugins| {
            plugins.indexers = common::indexers(vec![("tracker", tracker.clone())]);
            plugins.profiles = profiles.clone();
            plugins.download_client = Arc::new(|| None);
        });
        rig.profiles = profiles;
        Self { rig, tracker, save }
    }

    fn saved(&self, profiles: Value) {
        self.save.send_replace(parse(profiles));
    }

    /// A film of two hours under `profile`, holding `quality` of `gb` GB.
    async fn held_film(&self, profile: &str, quality: Value, gb: u64) {
        let (_, part_id) = self
            .matched_film(
                "Lark Meadow",
                2021,
                profile,
                PartState::Available,
                Some(120),
            )
            .await;
        self.store
            .call(move |c| {
                let path = "Lark Meadow (2021)/Lark Meadow (2021).mkv";
                common::hold(c, &part_id, "films", path, gb * GB, &quality.to_string())
            })
            .await
            .unwrap();
    }

    /// The Feed brings `name` of `gb` GB; the rounds that choose it.
    async fn chosen(&self, name: &str, gb: u64, at: i64) {
        let release = release_gb(name, gb);
        self.tracker.publish(vec![release.clone()]);
        self.tracker.find(vec![release]);
        self.run(at).await;
        self.run(at + MINUTE).await;
        assert_eq!(self.shadowed().await, [name], "the choice");
    }

    /// Every `title.shadow_matched`'s Release, oldest first.
    async fn shadowed(&self) -> Vec<String> {
        self.store
            .call(|c| {
                let mut statement = c.prepare(
                    "SELECT json_extract(payload, '$.release_name') FROM event
                     WHERE name = 'title.shadow_matched' ORDER BY seq",
                )?;
                let rows = statement.query_map([], |r| r.get::<_, String>(0))?;
                Ok(rows.collect::<Result<Vec<_>, _>>()?)
            })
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
    json!({"uhd": {"levels": [{"resolution": first}, {"resolution": second}]}})
}

/// A 2160p upgrade of a held 1080p film waits; the Profile is saved with 1080p first. Judged
/// again, the held file is better: the choice ends with no Tracker asked, and the film reads
/// held, not Shadowed.
#[tokio::test(start_paused = true)]
async fn a_saved_profile_that_rates_the_held_file_higher_ends_the_shadow_choice() {
    let h = Harness::shadow(uhd("2160p", "1080p"));
    let quality =
        json!({"source": "web_dl", "resolution": "1080p", "three_d": false, "interlaced": false});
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
    let got = h.call("title_read", json!({ "want_id": want_id })).await;
    assert_eq!(got["want"]["progress"]["missing"], 0, "{got}");
    assert_eq!(got["want"]["progress"]["available"], 1);

    for round in 1..5 {
        h.run(start + (10 + round) * MINUTE).await;
    }
    assert_eq!(h.tracker.searches(), searches, "no tracker asked");
    assert_eq!(h.shadowed().await, [UHD], "nothing chosen again");
}

/// 4K of 4 to 45 GB/h near 9, HDR preferred: a two-hour film is on target at 16.2 to 19.8 GB.
fn hdr() -> Value {
    json!({"hdr": {"levels": [{"resolution": "2160p", "min": "4GB/h", "max": "45GB/h",
                               "target": "9GB/h", "prefer_hdr": true}]}})
}

const HDR: &str = "Lark.Meadow.2021.2160p.WEB-DL.HDR10.x265-GRP";

/// A held 2160p file of 30 GB, its HDR not known: scored from its name, 933, an HDR copy on
/// target, 1300, is chosen. A scan then reads HDR10 from its headers: judged again, the held
/// side scores 1133 and the choice stands.
#[tokio::test(start_paused = true)]
async fn a_held_file_read_as_hdr10_is_scored_again_under_the_waiting_choice() {
    let h = Harness::shadow(hdr());
    let quality =
        json!({"source": "web_dl", "resolution": "2160p", "three_d": false, "interlaced": false});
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
    assert_eq!(first, [(json!("score_up"), json!(933))]);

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
    assert_eq!(again, [(json!("score_up"), json!(1133))], "{judged:?}");
    assert_eq!(judged.last().unwrap()["outcome"], "accepted");
    let job = h.chosen_job().await;
    assert_eq!(job["job"]["stage"], "fetch", "the choice stands: {job}");
    assert_eq!(job["job"]["state"], "running");
    assert_eq!(h.shadowed().await, [HDR], "recorded once");
}

/// A waiting choice is judged again at the next start, as its rules or the code may have
/// changed: a stored step that says another score for the held file gets a new one beside it.
/// A start that judges the same writes nothing.
#[tokio::test(start_paused = true)]
async fn a_waiting_choice_is_judged_again_once_at_each_start() {
    let mut h = Harness::shadow(hdr());
    let quality =
        json!({"source": "web_dl", "resolution": "2160p", "three_d": false, "interlaced": false});
    h.held_film("hdr", quality, 30).await;
    let start = now();
    h.run(start).await;
    h.chosen(HDR, 18, start + MINUTE).await;
    let held = |judged: &[Value]| {
        judged.last().unwrap()["detail"]["compared"][0]["held"]["score"]["total"].clone()
    };
    assert_eq!(held(&h.judged(HDR).await), 933);
    h.store
        .call(|c| {
            let sql = "UPDATE step_result
                       SET body = json_set(body, '$.detail.compared[0].held.score.total', 700)
                       WHERE json_type(body, '$.detail.compared') = 'array'";
            assert_eq!(c.execute(sql, [])?, 1);
            Ok(())
        })
        .await
        .unwrap();
    h.run(start + 5 * MINUTE).await;
    let before = h.judged(HDR).await;
    assert_eq!(held(&before), 700, "not judged again without a change");

    h.rig.restart();
    h.run(start + 10 * MINUTE).await;
    let judged = h.judged(HDR).await;
    assert_eq!(judged.len(), before.len() + 1, "{judged:?}");
    assert_eq!(held(&judged), 933);

    h.rig.restart();
    h.run(start + 15 * MINUTE).await;
    assert_eq!(h.judged(HDR).await.len(), judged.len(), "nothing new");
    assert_eq!(h.shadowed().await, [HDR], "the choice stands");
}
