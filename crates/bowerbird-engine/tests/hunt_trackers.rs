//! BEHAVIORS.md 3.10 and 4.10: a Job chooses only a Release whose Tracker is on and
//! used for the Title at the moment it chooses, whichever way the Release reached it.
#![allow(clippy::unwrap_used, reason = "tests")]

use crate::common;

use std::collections::BTreeMap;
use std::ops::Deref;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bowerbird_core::fake::FakeFeed;
use bowerbird_core::id::{IndexerId, TitleId};
use bowerbird_core::plugin::{ClientDownloadId, DownloadFigures, DownloadState, IndexerProtocol};
use bowerbird_core::{ErrorKind, Kind, OperationError, PartState, PlacementRule, Release, Span};
use common::{GB, Rig, World, levels, now};
use serde_json::json;

const HOUR: i64 = 3_600;
const BEST: &str = "Glass.Orchard.2019.2160p.WEB-DL.x265-A";
const NEXT: &str = "Glass.Orchard.2019.1080p.WEB-DL.x265-B";

fn offer(indexer: &str, name: &str, gb: u64) -> Release {
    Release {
        bytes: Some(gb * GB),
        seeders: Some(50),
        published_at: Some(bowerbird_core::date::timestamp(now())),
        ..common::release_from(indexer, name)
    }
}

/// `p` takes 2160p, else 1080p. One Tracker can be switched while the Engine runs.
struct Switched {
    rig: Rig,
    on: Arc<AtomicBool>,
    title: TitleId,
}

impl Deref for Switched {
    type Target = Rig;

    fn deref(&self) -> &Rig {
        &self.rig
    }
}

impl Switched {
    /// A missing film, two hours long. `tracker` is in Config as `id` only while on, as
    /// `Indexers::build` leaves one switched off out; `rest` always, but under `tracker` when
    /// they share an id.
    async fn new(
        id: &'static str,
        tracker: &Arc<FakeFeed>,
        rest: Option<(&'static str, Arc<FakeFeed>)>,
    ) -> Self {
        let on = Arc::new(AtomicBool::new(true));
        let (is_on, tracker) = (Arc::clone(&on), Arc::clone(tracker));
        let profiles = json!({
            "p": levels(&["2160p", "1080p"]),
            "hd": levels(&["1080p"]),
            "also-hd": levels(&["1080p"]),
        });
        let rig = Rig::with(World::new(), profiles, |plugins| {
            plugins.indexers = Arc::new(move || {
                let on = is_on.load(Ordering::SeqCst);
                (rest.clone().into_iter())
                    .chain(on.then(|| (id, Arc::clone(&tracker))))
                    .map(|(id, tracker)| (IndexerId::new(id), tracker as Arc<dyn IndexerProtocol>))
                    .collect::<BTreeMap<_, _>>()
            });
        });
        let missing = PartState::Missing;
        let (want, _) = rig
            .matched_film("Glass Orchard", 2019, "p", missing, Some(120))
            .await;
        Self {
            rig,
            on,
            title: want.title.id,
        }
    }

    fn switch(&self, on: bool) {
        self.on.store(on, Ordering::SeqCst);
    }

    async fn search(&self) {
        let searched = self.engine.search_title(self.title.clone()).await;
        searched.unwrap();
    }

    async fn ticks(&self, at: impl IntoIterator<Item = i64>) {
        for at in at {
            self.engine.tick_at(at).await.unwrap();
        }
    }

    async fn refusals(&self) -> i64 {
        self.count("SELECT count(*) FROM refusal").await
    }
}

/// A Feed's Release waits an hour for better, and its Tracker is switched off, or its Used for
/// narrowed to shows, before the Job chooses: the Release is left out and not refused. Switched
/// back, the same Release is still taken.
#[tokio::test]
async fn a_release_collected_before_its_tracker_was_switched_waits_until_it_is_back() {
    let shows = Arc::new(FakeFeed {
        has_feed: true,
        used_for: vec![PlacementRule {
            kind: Kind::Show,
            tags: Vec::new(),
        }],
        ..FakeFeed::default()
    });
    for (what, rest) in [("off", None), ("for shows only", Some(("tracker", shows)))] {
        let tracker = FakeFeed::new(true);
        let mut h = Switched::new("tracker", &tracker, rest).await;
        h.rig.engine = h.engine_waiting(
            Span::hours(1),
            h.mode,
            h.settings.clone(),
            h.plugins.clone(),
            h.library_config.clone(),
        );
        let start = now();
        h.engine.follow(start).await;
        tracker.publish([offer("tracker", BEST, 20)]);
        h.engine.follow(start + 60).await;
        h.ticks([start + 60]).await;
        assert_eq!(h.taken(), [""; 0], "{what}: collecting");

        h.switch(false);
        h.ticks([start + 2 * HOUR, start + 2 * HOUR + 1]).await;
        assert_eq!(h.taken(), [""; 0], "{what}: switched");
        assert_eq!(h.refusals().await, 0, "{what}: switched");

        h.switch(true);
        tracker.find(vec![offer("tracker", BEST, 20)]);
        h.search().await;
        let later = start + 3 * HOUR;
        h.ticks([later, later + 1, later + 2]).await;
        assert_eq!(h.taken(), [BEST], "{what}: switched back");
    }
}

/// A ruled-out Download's kept alternative from a Tracker switched off since does not replace
/// it and is not refused: with it switched on again, the next change does.
#[tokio::test]
async fn a_kept_alternative_replaces_a_ruled_out_download_only_while_its_tracker_is_on() {
    let a = FakeFeed::finding(vec![offer("a", BEST, 20)]);
    let b = FakeFeed::finding(vec![offer("b", NEXT, 8)]);
    let h = Switched::new("b", &b, Some(("a", a))).await;
    h.search().await;
    h.engine.tick().await.unwrap();
    assert_eq!(h.taken(), [BEST]);
    let set_profile = async |profile_id: &str| {
        let input = json!({ "title_id": h.title, "profile_id": profile_id });
        h.call("title_set_profile", input).await;
        h.engine.tick().await.unwrap();
    };

    h.switch(false);
    let figures = DownloadFigures {
        bytes: Some(20 * GB),
        bytes_done: Some(0),
        ..DownloadFigures::default()
    };
    let first = ClientDownloadId::new("fake-1");
    (h.client).set_status(&first, DownloadState::Downloading, 0.0, figures);
    set_profile("hd").await;
    assert_eq!(h.taken(), [BEST], "nothing taken from an off Tracker");
    assert!(h.client.removed().is_empty(), "the ruled-out one stays");
    assert_eq!(h.refusals().await, 0, "nothing refused");

    h.switch(true);
    set_profile("also-hd").await;
    assert_eq!(h.taken(), [BEST, NEXT], "on, it replaces the ruled-out one");
}

/// A pick from the kept list whose Tracker was switched off since finds no copy, and
/// nothing is refused: switched on again, the same pick is taken from the kept list. The
/// other Tracker stays on, so the ask reaches the pick.
#[tokio::test(start_paused = true)]
async fn a_pick_from_the_kept_list_waits_for_its_tracker_to_be_on() {
    let a = FakeFeed::finding(vec![offer("a", NEXT, 8)]);
    let b = FakeFeed::finding(vec![offer("b", BEST, 20)]);
    let h = Switched::new("b", &b, Some(("a", a))).await;
    h.call("title_list_releases", json!({ "title_id": h.title }))
        .await;

    h.switch(false);
    let pick = json!({ "title_id": h.title, "release_name": BEST });
    let error = h
        .try_call("title_set_pick", pick.clone())
        .await
        .unwrap_err();
    assert_eq!(error.kind, ErrorKind::NotFound, "{error:?}");
    h.ticks([now()]).await;
    assert_eq!(h.taken(), [""; 0], "nothing fetched while off");
    assert_eq!(h.refusals().await, 0, "nothing refused");

    h.switch(true);
    h.call("title_set_pick", pick).await;
    h.ticks([now(), now() + 1]).await;
    assert_eq!(h.taken(), [BEST], "switched on, the pick is taken");
    assert_eq!(b.searches(), 1, "from the kept list");
}

/// A Job whose add the down client holds back, its Tracker switched off before the add runs
/// again: the Job ends with nothing refused, and switched on again the Release is taken.
#[tokio::test]
async fn a_tracker_switched_off_while_an_add_is_held_back_refuses_nothing() {
    let tracker = FakeFeed::finding(vec![offer("tracker", BEST, 20)]);
    let h = Switched::new("tracker", &tracker, None).await;
    let down = OperationError::new(ErrorKind::Unavailable, "connection refused");
    h.client.fail_adds(Some(down));
    h.search().await;
    let start = now();
    h.ticks([start]).await;
    assert_eq!(h.taken(), [BEST], "the add was tried");

    h.switch(false);
    h.client.fail_adds(None);
    h.ticks([start + 1, start + 2]).await;
    assert_eq!(h.taken(), [BEST], "nothing fetched while off");
    assert_eq!(h.refusals().await, 0, "nothing refused while off");

    h.switch(true);
    h.search().await;
    h.ticks([start + 3, start + 4]).await;
    assert_eq!(h.taken(), [BEST, BEST], "switched on, it is taken");
}
