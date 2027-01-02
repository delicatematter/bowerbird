//! Links and Feed polls of different Trackers go side by side: one that hangs holds back no
//! other Tracker's download. The paused tokio clock is the real limiter's clock.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test helpers, outside #[test] functions"
)]

use std::collections::HashSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bowerbird_core::fake::{FakeFeed, torrent_of};
use bowerbird_core::id::{TitleId, TrackerId};
use bowerbird_core::plugin::{ClientDownloadId, DownloadFile};
use bowerbird_core::{ErrorKind, Mode, OperationError, PartState, Release};
use bowerbird_engine::CrossSeedTo;
use bowerbird_http::{HttpClient, RateLimit, RateLimitKey};
use futures::FutureExt as _;
use serde_json::json;
use tokio::sync::Barrier;
use tokio::task::JoinHandle;
use tokio::time::Instant;

use crate::common::{self, Answering, Rig, World, levels, release_from};

const AMBER: &str = "Amber.Field.2019.1080p.WEB-DL-GRP";
const BIRCH: &str = "Birch.Lane.2019.1080p.WEB-DL-GRP";
const CEDAR: &str = "Cedar.Point.2019.1080p.WEB-DL-GRP";

const HELD_BYTES: u64 = 10_000_000_000;
const HD: &str =
    r#"{"source":null,"resolution":"1080p","modifier":null,"three_d":false,"interlaced":false}"#;

/// Two Trackers with a Feed: `slow` has Amber Field and Cedar Point, `quick` has Birch Lane.
struct Lib {
    rig: Rig,
    slow: Arc<Answering>,
    quick: Arc<Answering>,
}

fn tracker(id: &'static str, films: &'static [(&'static str, &'static str)]) -> Arc<Answering> {
    Answering::over(FakeFeed::new(true), move |query| {
        let found = (films.iter()).filter(|(film, _)| *film == query.name);
        let found = found.map(|(_, release)| release_from(id, release));
        futures::future::ready(Ok(found.collect())).boxed()
    })
}

/// The next link asked of `tracker` never comes.
fn hangs(tracker: &Answering) {
    (tracker.at_fetch.lock().unwrap()).push_back(futures::future::pending().boxed());
}

impl Lib {
    fn new(mode: Mode) -> Self {
        let slow = tracker("slow", &[("Amber Field", AMBER), ("Cedar Point", CEDAR)]);
        let quick = tracker("quick", &[("Birch Lane", BIRCH)]);
        let mut world = World::new();
        world.mode = mode;
        let profiles = json!({
            "hd": levels(&["1080p"]),
            "target": { "levels": [{ "resolution": "1080p", "target": "8GB/h" }] },
        });
        let rig = Rig::with(world, profiles, |plugins| {
            plugins.trackers =
                common::trackers(vec![("slow", slow.clone()), ("quick", quick.clone())]);
        });
        Self { rig, slow, quick }
    }

    async fn searched(&self, film: &str) -> TitleId {
        let film = (self.rig).matched_film(film, 2019, "hd", PartState::Missing, None);
        let title_id = film.await.0.title.id;
        self.rig
            .engine
            .search_title(title_id.clone())
            .await
            .unwrap();
        title_id
    }

    /// Amber Field held as an adopted file as long as `slow`'s Release of it, so that one's file
    /// list is read before it is chosen.
    async fn amber_held(&self) -> Release {
        let film = self.rig.matched_film(
            "Amber Field",
            2019,
            "target",
            PartState::Available,
            Some(120),
        );
        let part_id = film.await.1;
        (self.rig.store)
            .call(move |c| {
                let path = "Amber Field (2019)/Amber Field (2019).mkv";
                common::hold(c, &part_id, "films", path, HELD_BYTES, HD)
            })
            .await
            .unwrap();
        Release {
            bytes: Some(HELD_BYTES + 5000),
            seeders: Some(50),
            ..release_from("slow", AMBER)
        }
    }

    /// Waits until the client was given `names`, in this order.
    async fn until_taken(&self, names: &[&str], within: u64) {
        let taken = until(|| self.rig.taken() == names);
        if (tokio::time::timeout(Duration::from_secs(within), taken).await).is_err() {
            panic!("taken: {:?}, not {names:?}", self.rig.taken());
        }
    }
}

async fn until(holds: impl Fn() -> bool) {
    let mut every = tokio::time::interval(Duration::from_millis(100));
    while !holds() {
        every.tick().await;
    }
}

/// The worker's rounds, one a second.
struct Worker {
    task: JoinHandle<()>,
    rounds: Arc<AtomicUsize>,
}

impl Worker {
    fn abort(&self) {
        self.task.abort();
    }

    /// Waits until `more` rounds ended.
    async fn goes_on(&self, more: usize) {
        let last = self.rounds.load(Ordering::Relaxed) + more;
        until(|| self.rounds.load(Ordering::Relaxed) >= last).await;
    }
}

fn work(rig: &Rig) -> Worker {
    let (engine, rounds) = (rig.engine.clone(), Arc::<AtomicUsize>::default());
    let ended = Arc::clone(&rounds);
    let task = tokio::spawn(async move {
        let mut every = tokio::time::interval(Duration::from_secs(1));
        every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            every.tick().await;
            engine.round_at(common::now()).await.unwrap();
            ended.fetch_add(1, Ordering::Relaxed);
        }
    });
    Worker { task, rounds }
}

/// The other film at the hanging Tracker waits its turn, and gets it once the first is canceled;
/// the canceled one is never added.
#[tokio::test(start_paused = true)]
async fn a_link_that_never_comes_holds_back_only_its_own_tracker() {
    let lib = Lib::new(Mode::Active);
    hangs(&lib.slow);
    let amber = lib.searched("Amber Field").await;
    let worker = work(&lib.rig);
    until(|| lib.slow.at_fetch.lock().unwrap().is_empty()).await;
    lib.searched("Cedar Point").await;
    lib.searched("Birch Lane").await;
    lib.until_taken(&[BIRCH], 10).await;
    worker.goes_on(60).await;
    assert_eq!(lib.rig.taken(), [BIRCH], "one link at a time");

    let cancel = json!({ "title_id": amber });
    lib.rig.call("title_cancel", cancel).await;
    lib.until_taken(&[BIRCH, CEDAR], 10).await;
    worker.goes_on(60).await;
    assert_eq!(lib.rig.taken(), [BIRCH, CEDAR]);
    worker.abort();
}

/// Links go no faster than the Tracker's Rate limit, here one a minute.
#[tokio::test(start_paused = true)]
async fn links_keep_the_rate_limit_of_their_tracker() {
    let lib = Lib::new(Mode::Active);
    let key = RateLimitKey::Tracker(TrackerId::new("slow"));
    let http = HttpClient::new().unwrap();
    http.set_rate_limit(&key, Some(RateLimit::per_minute(1, 1)));
    let went = Arc::<Mutex<Vec<Instant>>>::default();
    // The limiter's first turn is free, so one goes before.
    drop(http.turn(&key).await.unwrap());
    let start = Instant::now();
    for _ in 0..2 {
        let (http, key, went) = (http.clone(), key.clone(), Arc::clone(&went));
        let turn = async move {
            drop(http.turn(&key).await.unwrap());
            went.lock().unwrap().push(Instant::now());
        };
        (lib.slow.at_fetch.lock().unwrap()).push_back(turn.boxed());
    }
    for film in ["Amber Field", "Cedar Point", "Birch Lane"] {
        lib.searched(film).await;
    }
    let worker = work(&lib.rig);
    lib.until_taken(&[BIRCH], 10).await;
    until(|| lib.rig.taken().len() == 3).await;
    worker.abort();
    let went = went.lock().unwrap().clone();
    assert!(went[0] - start >= Duration::from_secs(60), "{went:?}");
    assert!(went[1] - went[0] >= Duration::from_secs(60), "{went:?}");
}

/// One the Tracker answered with a pause, so no failed try is counted. The poll interval is 30
/// seconds, and the rounds come one a second.
#[tokio::test(start_paused = true)]
async fn a_link_that_failed_is_asked_for_again_after_the_poll_interval() {
    let lib = Lib::new(Mode::Active);
    let mut paused = OperationError::new(ErrorKind::Unavailable, "too many calls");
    paused.retry_after = Some(Duration::from_secs(600));
    *lib.slow.feed.link_error.lock().unwrap() = Some(paused);
    lib.searched("Amber Field").await;
    let worker = work(&lib.rig);
    let asked = || lib.slow.feed.fetched.lock().unwrap().len();
    until(|| asked() == 1).await;
    worker.goes_on(25).await;
    assert_eq!(asked(), 1);
    worker.goes_on(10).await;
    assert_eq!(asked(), 2);
    *lib.slow.feed.link_error.lock().unwrap() = None;
    lib.until_taken(&[AMBER], 40).await;
    worker.abort();
}

/// In Shadow a choice that replaces a file reads its Release's file list first.
#[tokio::test(start_paused = true)]
async fn a_file_list_that_never_comes_holds_back_no_other_shadow_choice() {
    let lib = Lib::new(Mode::Shadow);
    let amber = Release {
        bytes: Some(HELD_BYTES * 8 / 5),
        ..lib.amber_held().await
    };
    hangs(&lib.slow);
    lib.slow.feed.publish([amber]);
    lib.rig.engine.follow(common::now()).await;
    let worker = work(&lib.rig);
    until(|| lib.slow.at_fetch.lock().unwrap().is_empty()).await;
    lib.searched("Birch Lane").await;
    let chosen = async {
        let shadowed = "SELECT count(*) FROM event WHERE name = 'title.shadow_matched'";
        let mut every = tokio::time::interval(Duration::from_millis(100));
        while lib.rig.count(shadowed).await == 0 {
            every.tick().await;
        }
    };
    (tokio::time::timeout(Duration::from_secs(10), chosen).await).expect("Birch Lane is chosen");
    worker.abort();
}

/// Each Feed answers only once the other is asked too.
#[tokio::test(start_paused = true)]
async fn feeds_are_polled_side_by_side() {
    let lib = Lib::new(Mode::Active);
    let both = Arc::new(Barrier::new(2));
    for tracker in [&lib.slow, &lib.quick] {
        let both = Arc::clone(&both);
        let asked = async move {
            both.wait().await;
        };
        (tracker.at_page.lock().unwrap()).push_back(asked.boxed());
    }
    let polls = lib.rig.engine.follow(common::now());
    let polls = tokio::time::timeout(Duration::from_secs(60), polls).await;
    let polls = polls.expect("both are asked at once");
    assert_eq!((polls.feeds, polls.read), (2, 2));
}

/// Amber Field's Release waits for its file list; the others of the same polls do not. They are
/// offered in no set order, so there are many.
#[tokio::test(start_paused = true)]
async fn a_file_list_that_never_comes_holds_back_no_other_title_of_a_feed() {
    let lib = Lib::new(Mode::Active);
    let amber = lib.amber_held().await;
    let others = ["Birch", "Cedar", "Dune", "Elm", "Fern", "Gorse", "Hazel"];
    for other in others {
        let name = format!("{other} Lane");
        (lib.rig)
            .matched_film(&name, 2019, "hd", PartState::Missing, None)
            .await;
        let release = format!("{other}.Lane.2019.1080p.WEB-DL-GRP");
        lib.quick.feed.publish([release_from("quick", &release)]);
    }
    hangs(&lib.slow);
    lib.slow.feed.publish([amber]);
    let engine = lib.rig.engine.clone();
    let following = tokio::spawn(async move { engine.follow(common::now()).await });
    let worker = work(&lib.rig);
    let all_taken = until(|| lib.rig.taken().len() == others.len());
    (tokio::time::timeout(Duration::from_secs(10), all_taken).await).expect("all but Amber Field");
    let reading = lib.slow.at_fetch.lock().unwrap().is_empty();
    assert!(reading && !following.is_finished(), "still reading");
    following.abort();
    worker.abort();
}

#[tokio::test(start_paused = true)]
async fn a_cross_seed_s_link_that_never_comes_holds_back_no_other_trackers() {
    // Whichever is asked first.
    for hanging in ["first", "second"] {
        cross_seeds_but_to(hanging).await;
    }
}

/// `home` brings Birch Lane; `first` and `second` list the same files, and the link of `hanging`
/// never comes.
async fn cross_seeds_but_to(hanging: &str) {
    const FILE: &str = "Birch.Lane.2019.1080p.WEB-DL-GRP.mkv";
    let film: Vec<u8> = (0..40_000_u32).map(|at| (at % 251) as u8).collect();
    let trackers = ["home", "first", "second"].map(|id| {
        let release = Release {
            bytes: Some(film.len() as u64),
            seeders: Some(if id == "home" { 90 } else { 5 }),
            ..release_from(id, BIRCH)
        };
        let tracker = Answering::new(move |_| vec![release.clone()]);
        let torrents = &tracker.feed.torrents;
        (torrents.lock().unwrap()).insert(BIRCH.into(), torrent_of(FILE, &film));
        (id, tracker)
    });
    let on: HashSet<TrackerId> = ["first", "second"].map(TrackerId::new).into();
    let mut world = World::new();
    world.storage.allow_unchecked_files = true;
    let rig = Rig::with(world, json!({ "hd": levels(&["1080p"]) }), |plugins| {
        plugins.trackers = common::trackers(
            (trackers.iter())
                .map(|(id, tracker)| (*id, tracker.clone() as _))
                .collect(),
        );
        plugins.cross_seeding =
            Arc::new(move |tracker| on.contains(tracker).then_some(CrossSeedTo::Strict));
    });
    let of = |hangs: bool| {
        let other = (trackers.iter()).find(|(id, _)| *id != "home" && (*id == hanging) == hangs);
        &other.unwrap().1
    };
    let (slow, quick) = (of(true), of(false));
    let want = rig.matched_film("Birch Lane", 2019, "hd", PartState::Missing, None);
    let title_id = want.await.0.title.id;
    rig.engine.search_title(title_id).await.unwrap();
    rig.engine.tick().await.unwrap();
    assert_eq!(rig.taken(), [BIRCH], "taken from home");
    hangs(slow);

    let path = rig.path("downloads").join(FILE);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, &film).unwrap();
    let bytes = film.len() as u64;
    (rig.client).complete(
        &ClientDownloadId::new("fake-1"),
        vec![DownloadFile { path, bytes }],
    );
    let worker = work(&rig);
    let added = until(|| !rig.client.over_files().is_empty());
    (tokio::time::timeout(Duration::from_secs(30), added).await).expect("the other's is added");
    assert_eq!(quick.feed.fetched.lock().unwrap().len(), 1, "once");
    let answered = !slow.feed.fetched.lock().unwrap().is_empty();
    assert!(!answered, "still waiting");
    assert!(slow.at_fetch.lock().unwrap().is_empty(), "asked");
    worker.abort();
}
