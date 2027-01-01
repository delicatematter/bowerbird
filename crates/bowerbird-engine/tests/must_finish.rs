//! A running Download past the share of the whole torrent its Tracker sets is finished before
//! anything Bowerbird chose itself, and a person who stops it is told first.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use crate::common;

use std::ops::Deref;
use std::path::PathBuf;
use std::sync::Arc;

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{PartId, TitleId};
use bowerbird_core::plugin::{
    ClientDownloadId, DownloadFigures, DownloadFile, DownloadState, IndexerProtocol,
};
use bowerbird_core::{Event, PartState, RefusalCause, TitleFlag};
use bowerbird_engine::MustFinish;
use bowerbird_wants::want;
use common::{GB, Rig, World, levels, now, release_gb};
use serde_json::{Value, json};

const FIRST: &str = "Arrow.Lake.2019.1080p.WEB-DL-GROUP";
const BETTER: &str = "Arrow.Lake.2019.2160p.WEB-DL-GROUP";
const LINE: &str = "Counts as a Hit&Run on Tracker One";

/// A film whose [`FIRST`], 8 GB of a torrent, is downloading.
struct Downloading {
    rig: Rig,
    tracker: Arc<FakeFeed>,
    title_id: TitleId,
    part: PartId,
}

impl Deref for Downloading {
    type Target = Rig;

    fn deref(&self) -> &Rig {
        &self.rig
    }
}

impl Downloading {
    /// `done_gb` of it is down, of a torrent of `whole_gb`. With `held`, it replaces a file.
    async fn new(share: Option<&'static str>, whole_gb: u64, done_gb: f64, held: bool) -> Self {
        Self::beside(None, share, whole_gb, done_gb, held).await
    }

    /// As [`Downloading::new`], with a second Tracker.
    async fn beside(
        second: Option<Arc<FakeFeed>>,
        share: Option<&'static str>,
        whole_gb: u64,
        done_gb: f64,
        held: bool,
    ) -> Self {
        let tracker = FakeFeed::new(true);
        let profiles = json!({
            "two": levels(&["2160p", "1080p"]),
            "uhd": levels(&["2160p"]),
        });
        let rig = Rig::with(World::new(), profiles, |plugins| {
            let mut trackers: Vec<(&str, Arc<dyn IndexerProtocol>)> =
                vec![("tracker", tracker.clone())];
            trackers.extend(second.map(|second| ("second", second as _)));
            plugins.indexers = common::indexers(trackers);
            plugins.hit_and_run_threshold = Arc::new(move |_| {
                Some(MustFinish {
                    at: share?.parse().unwrap(),
                    tracker: "Tracker One".to_owned(),
                })
            });
        });
        let (want, part) = rig
            .matched_film("Arrow Lake", 2019, "two", PartState::Missing, Some(120))
            .await;
        let this = Self {
            rig,
            tracker,
            title_id: want.title.id,
            part,
        };
        if held {
            this.hold_720p().await;
        }
        this.feed(FIRST).await;
        assert_eq!(this.taken(), [FIRST], "sent");
        this.reaches(1, whole_gb, done_gb).await;
        this
    }

    /// `done_gb` of the `n`th Download is down, of a torrent of `whole_gb`.
    async fn reaches(&self, n: usize, whole_gb: u64, done_gb: f64) {
        let figures = DownloadFigures {
            bytes: Some(8 * GB),
            total_bytes: Some(whole_gb * GB),
            bytes_done: Some((done_gb * 1e9) as u64),
            ..DownloadFigures::default()
        };
        (self.client).set_status(&id(n), DownloadState::Downloading, 0.0, figures);
        self.tick().await;
    }

    async fn hold_720p(&self) {
        let path = "Arrow Lake (2019)/Arrow Lake (2019).mkv";
        let on_disk = self.path("films").join(path);
        std::fs::create_dir_all(on_disk.parent().unwrap()).unwrap();
        std::fs::write(&on_disk, b"").unwrap();
        let part = self.part.clone();
        self.store
            .call(move |c| {
                want::set_part_state(c, &part, PartState::Available)?;
                let quality = r#"{"source":"web_dl","resolution":"720p","modifier":null}"#;
                common::hold(c, &part, "films", path, 4 * GB, quality)?;
                Ok(())
            })
            .await
            .unwrap();
    }

    /// `name` appears in the Feed, and in what a search finds.
    async fn feed(&self, name: &str) {
        self.tracker.publish([release_gb(name, 8)]);
        self.engine.follow(now()).await;
        self.tick().await;
    }

    async fn flags(&self) -> Value {
        let input = json!({ "title_id": self.title_id });
        self.call("title_read", input).await["flags"].clone()
    }

    async fn job_id(&self) -> Value {
        let input = json!({ "title_id": self.title_id, "state": "running" });
        self.call("job_list", input).await["items"][0]["id"].clone()
    }
}

fn id(n: usize) -> ClientDownloadId {
    ClientDownloadId::new(format!("fake-{n}"))
}

/// The share is of the whole torrent, and with none a Download is always given up.
#[tokio::test]
async fn a_feeds_better_release_replaces_only_a_download_its_tracker_lets_go() {
    for (case, share, whole_gb, done_gb, replaced) in [
        ("no share", None, 8, 7.9, true),
        ("under", Some("10%"), 8, 0.7, true),
        ("at the share", Some("10%"), 8, 0.8, false),
        ("past", Some("10%"), 8, 4.0, false),
        ("most of one episode of a pack", Some("10%"), 96, 7.9, true),
    ] {
        let d = Downloading::new(share, whole_gb, done_gb, false).await;
        let mut events = d.bus.subscribe();
        d.feed(BETTER).await;
        if replaced {
            assert_eq!(d.taken(), [FIRST, BETTER], "{case}");
            assert_eq!(d.client.removed(), [id(1)], "{case}");
            assert_eq!(d.flags().await, Value::Null, "{case}");
            let cause =
                std::iter::from_fn(|| events.try_recv().ok()).find_map(|logged| {
                    match logged.event {
                        Event::TitleDownloadReplaced { cause, .. } => Some(cause),
                        _ => None,
                    }
                });
            assert_eq!(cause, Some(RefusalCause::Bettered), "{case}");
            let refused = json!({ "title_id": d.title_id });
            let refused = d.call("title_list_refusals", refused).await;
            assert_eq!(refused["refusals"], json!([]), "{case}: not refused");
        } else {
            assert_eq!(d.taken(), [FIRST], "{case}");
            assert_eq!(d.client.removed(), [], "{case}");
            assert_eq!(d.flags().await, json!(["search_again"]), "{case}");
        }
    }
}

/// The Download that had to finish is placed, then the Schedule searches once and takes the
/// flag.
#[tokio::test(start_paused = true)]
async fn a_flagged_title_is_searched_once_its_download_is_placed() {
    let d = Downloading::new(Some("10%"), 8, 4.0, false).await;
    d.feed(BETTER).await;
    d.tracker.find(vec![release_gb(BETTER, 8)]);

    let searches = d.tracker.searches();
    assert_eq!(d.search_again().await, 0, "running");
    assert_eq!(d.flags().await, json!(["search_again"]), "running");

    let path = PathBuf::from(format!("/downloads/{FIRST}.mkv"));
    let bytes = 8 * GB;
    (d.client).complete(&id(1), vec![DownloadFile { path, bytes }]);
    d.tick().await;
    d.tick().await;
    assert_eq!(d.live().await.len(), 1, "placed");
    assert_eq!(d.taken(), [FIRST], "placed: nothing before the schedule");
    assert_eq!(d.tracker.searches(), searches, "placed: not searched");

    assert_eq!(d.search_again().await, 1, "the schedule");
    d.tick().await;
    assert_eq!(d.taken(), [FIRST, BETTER], "the schedule");
    assert_eq!(d.flags().await, Value::Null, "the schedule");
    assert_eq!(d.search_again().await, 0, "a day later");
}

/// The flag stays while any Tracker asked is down. The search waits for it, so the next run queues
/// no other, and it takes the better Release once the Tracker is back.
#[tokio::test(start_paused = true)]
async fn a_flag_stays_until_every_tracker_asked_has_answered() {
    for (case, others) in [("its only tracker", false), ("one of two", true)] {
        let second = others.then(|| FakeFeed::new(true));
        let d = Downloading::beside(second.clone(), Some("10%"), 8, 4.0, false).await;
        d.feed(BETTER).await;
        let path = PathBuf::from(format!("/downloads/{FIRST}.mkv"));
        let bytes = 8 * GB;
        (d.client).complete(&id(1), vec![DownloadFile { path, bytes }]);
        d.tick().await;
        d.tick().await;

        let lost = second.as_ref().unwrap_or(&d.tracker);
        lost.find(vec![release_gb(BETTER, 8)]);
        *lost.down.lock().unwrap() = true;
        for (run, queued) in [(1, 1), (2, 0)] {
            assert_eq!(d.search_again().await, queued, "{case}: {run}");
            d.tick().await;
            assert_eq!(d.taken(), [FIRST], "{case}: {run}");
            assert_eq!(d.flags().await, json!(["search_again"]), "{case}: {run}");
        }

        *lost.down.lock().unwrap() = false;
        tokio::time::advance(std::time::Duration::from_secs(601)).await;
        assert_eq!(d.search_again().await, 0, "{case}: back");
        d.tick().await;
        assert_eq!(d.taken(), [FIRST, BETTER], "{case}: back");
        assert_eq!(d.flags().await, Value::Null, "{case}: back");
    }
}

/// An older build stored two flags: each reads as the one there is now, about the Parts of both.
#[tokio::test]
async fn the_flags_an_older_build_stored_are_searched_again() {
    let d = Downloading::new(None, 8, 0.0, false).await;
    let part = d.part.clone();
    let stored = json!({ "needs_upgrading": [part], "search_when_loaded": [PartId::generate()] });
    let title_id = d.title_id.clone();
    (d.store)
        .call(move |c| {
            c.execute(
                "UPDATE title SET body = json_set(body, '$.flags', json(?2)) WHERE id = ?1",
                (&title_id, stored.to_string()),
            )?;
            Ok(())
        })
        .await
        .unwrap();
    assert_eq!(d.flags().await, json!(["search_again"]));
    let flagged = (d.store).call(|c| want::flagged(c, TitleFlag::SearchAgain));
    let [(_, parts)] = &flagged.await.unwrap()[..] else {
        panic!("one title is flagged");
    };
    assert!(parts.len() == 2 && parts.contains(&d.part), "{parts:?}");
}

/// One with a Feed alone is not asked, so the flag does not wait for it, and it starts no search.
#[tokio::test(start_paused = true)]
async fn a_flag_waits_for_no_tracker_without_a_search() {
    let feed_only = Arc::new(FakeFeed {
        has_feed: true,
        feed_only: true,
        ..FakeFeed::default()
    });
    *feed_only.down.lock().unwrap() = true;
    let d = Downloading::beside(Some(feed_only.clone()), Some("10%"), 8, 4.0, false).await;
    d.feed(BETTER).await;
    let path = PathBuf::from(format!("/downloads/{FIRST}.mkv"));
    let bytes = 8 * GB;
    (d.client).complete(&id(1), vec![DownloadFile { path, bytes }]);
    d.tick().await;
    d.tick().await;
    assert_eq!(d.flags().await, json!(["search_again"]));

    assert_eq!(d.search_again().await, 1);
    d.tick().await;
    assert_eq!(d.flags().await, Value::Null);
    assert_eq!(feed_only.searches(), 0);
}

/// BEHAVIORS.md 2.13: a Profile that rules it out does not stop it either.
#[tokio::test]
async fn a_ruled_out_download_past_the_share_finishes() {
    for (done_gb, taken) in [(0.5, vec![FIRST, BETTER]), (4.0, vec![FIRST])] {
        let d = Downloading::new(Some("10%"), 8, done_gb, false).await;
        d.tracker.find(vec![release_gb(BETTER, 8)]);
        let input = json!({ "title_id": d.title_id, "profile_id": "uhd" });
        let mut plan = input.clone();
        plan["plan"] = json!(true);
        let plan = d.call("title_update", plan).await;
        let replaceable = plan["ruled_out"].as_array().unwrap().len();
        assert_eq!(replaceable, taken.len() - 1, "{done_gb} GB down: {plan}");
        d.call("title_set_profile", input).await;
        for _ in 0..3 {
            d.tick().await;
        }
        assert_eq!(d.taken(), taken, "{done_gb} GB down");
        let kept = d.flags().await == json!(["search_again"]);
        assert_eq!(kept, taken.len() == 1, "{done_gb} GB down");
    }
}

/// BEHAVIORS.md 5.2: a stuck Download is canceled only while its Tracker lets it go, also a
/// pick and one that would replace a held file. Past the share it stays and reads Stalled.
#[tokio::test]
async fn a_stuck_download_is_canceled_only_under_the_share() {
    for (case, share, done_gb, held, picked, canceled) in [
        ("no share", None, 7.9, false, false, true),
        ("under", Some("10%"), 0.7, false, false, true),
        (
            "under, over a held file",
            Some("10%"),
            0.7,
            true,
            false,
            true,
        ),
        ("under, a pick", Some("10%"), 0.7, false, true, true),
        ("at the share", Some("10%"), 0.8, false, false, false),
        ("past, a pick", Some("10%"), 4.0, false, true, false),
    ] {
        let d = Downloading::new(share, 8, done_gb, held).await;
        let mut gone = Vec::new();
        if picked {
            d.tracker.find(vec![release_gb(BETTER, 8)]);
            let input = json!({ "title_id": d.title_id, "release_names": [BETTER] });
            d.call("title_update", input).await;
            d.tick().await;
            gone.push(id(1));
        }
        tokio::time::pause();
        let running = 1 + gone.len();
        d.reaches(running, 8, done_gb).await;
        tokio::time::advance(std::time::Duration::from_secs(7 * 24 * 3_600)).await;
        d.tick().await;
        d.engine.give_up_stuck().await.unwrap();
        d.tick().await;
        if canceled {
            gone.push(id(running));
        }
        assert_eq!(d.client.removed(), gone, "{case}");
        assert_eq!(d.flags().await, Value::Null, "{case}");
        assert_eq!(d.live().await.len(), usize::from(held), "{case}: the file");
        let input = json!({ "title_id": d.title_id });
        let refused = d.call("title_list_refusals", input).await;
        let stuck = (refused["refusals"].as_array().unwrap().iter())
            .filter(|refusal| refusal["blocked_by"] == "bowerbird")
            .count();
        assert_eq!(stuck, usize::from(canceled), "{case}: blocked");
        if !canceled {
            let listed = d.call("download_list", json!({})).await;
            let kind = &listed["items"][0]["stuck"]["kind"];
            assert_eq!(kind, "stalled", "{case}");
        }
        tokio::time::resume();
    }
}

/// Every way a person or an agent stops it says so first, only past the share. A pick then
/// goes through.
#[tokio::test]
async fn stopping_a_download_past_the_share_says_so_first() {
    for (done_gb, line) in [(0.5, None), (4.0, Some(LINE))] {
        let d = Downloading::new(Some("10%"), 8, done_gb, true).await;
        let (title_id, one) = (&d.title_id, json!(line));
        let each: Vec<&str> = line.into_iter().collect();
        let case = format!("{done_gb} GB down");

        let input = json!({ "job_id": d.job_id().await, "plan": true });
        let cancel = d.call("title_cancel_download", input).await;
        assert_eq!(cancel["hit_and_run"], one, "{case}: cancel");
        assert_eq!(cancel["change"], Value::Null, "{case}: cancel");

        let input = json!({ "title_id": title_id, "plan": true });
        let stop = d.call("title_cancel", input).await;
        assert_eq!(stop["hit_and_run"], json!(each), "{case}: cancel the film");
        assert_eq!(stop["state"], "canceled", "{case}: as it would be");
        assert_eq!(stop["change"], Value::Null, "{case}: cancel the film");
        let read = d.call("title_read", json!({ "title_id": title_id })).await;
        assert_ne!(read["want"]["state"], "canceled", "{case}: only a plan");

        let input = json!({ "title_id": title_id, "plan": true });
        let remove = d.call("title_delete", input).await;
        assert_eq!(remove["hit_and_run"], json!(each), "{case}: remove");

        let changes = json!([
            { "kind": "title.set_locked", "title_id": title_id, "locked": true },
            { "kind": "title.remove", "title_id": title_id },
        ]);
        let input = json!({ "changes": changes, "plan": true });
        let tasks = d.call("task_add", input).await;
        for (n, name) in ["lock", "remove"].into_iter().enumerate() {
            let said = tasks["items"][n]["hit_and_run"].as_array();
            let said = said.cloned().unwrap_or_default();
            assert_eq!(json!(said), json!(each), "{case}: {name} task");
        }
        assert_eq!(d.client.removed(), [], "{case}: plans stop nothing");

        d.tracker
            .find(vec![release_gb(FIRST, 8), release_gb(BETTER, 8)]);
        let listed = d
            .call("title_list_releases", json!({ "title_id": title_id }))
            .await;
        assert_eq!(listed["hit_and_run"], one, "{case}: Choose");
        let mut input = json!({ "title_id": title_id, "release_names": [BETTER], "plan": true });
        let plan = d.call("title_update", input.clone()).await;
        let stopped = &plan["canceled"][0];
        assert_eq!(stopped["release_name"], json!(FIRST), "{case}: pick's plan");
        assert_eq!(stopped["hit_and_run"], one, "{case}: pick's plan");

        input["plan"] = json!(false);
        d.call("title_update", input).await;
        d.tick().await;
        assert_eq!(d.taken(), [FIRST, BETTER], "{case}: picked");
        assert_eq!(d.client.removed(), [id(1)], "{case}: picked");
        assert_eq!(d.flags().await, Value::Null, "{case}: picked");
    }
}

/// Each run queues one ordinary search a flagged Title, and none while one waits. Canceled, the
/// flag stays, so the next run queues it again.
#[tokio::test]
async fn search_again_queues_one_task_a_title_and_a_canceled_one_keeps_the_mark() {
    let d = Downloading::new(None, 8, 0.0, false).await;
    let path = PathBuf::from(format!("/downloads/{FIRST}.mkv"));
    let bytes = 8 * GB;
    (d.client).complete(&id(1), vec![DownloadFile { path, bytes }]);
    d.tick().await;
    d.tick().await;
    let (title_id, part) = (d.title_id.clone(), d.part.clone());
    (d.store)
        .call(move |c| want::set_flag(c, &title_id, TitleFlag::SearchAgain, &[part]))
        .await
        .unwrap();
    let searches = d.tracker.searches();
    let queued = async || {
        let list = d.engine.list_tasks(Default::default()).await.unwrap();
        let tasks = list.page.items.into_iter();
        let queued = tasks.filter(|task| json!(task.state) == "queued");
        queued
            .map(|task| (task.id, task.change.kind.to_string(), task.background))
            .collect::<Vec<_>>()
    };

    for (run, added) in [("first", 1), ("while it waits", 0)] {
        assert_eq!(d.engine.search_again().await.unwrap(), added, "{run}");
        let [(_, kind, background)] = &queued().await[..] else {
            panic!("{run}: one task");
        };
        assert_eq!((kind.as_str(), *background), ("title.search", false));
    }
    let task = queued().await.remove(0).0;
    d.engine.cancel_task(task).await.unwrap();
    assert_eq!(d.flags().await, json!(["search_again"]), "canceled");
    assert_eq!(d.tracker.searches(), searches, "canceled");
    assert_eq!(d.engine.search_again().await.unwrap(), 1, "the next run");
}
