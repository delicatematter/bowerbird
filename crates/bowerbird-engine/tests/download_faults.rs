//! BEHAVIORS.md 5.2: a Release the client will not take, or a Download that fails, disappears or
//! arrives far smaller than promised, is refused, never chosen again, and the next best
//! tried at once, however many were refused before. A Download stuck past its time is
//! replaced once another is found (#1055). Each case for a film and for a show's episode.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

mod common;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bowerbird_core::fake::{FakeFeed, FakeMetadataSource};
use bowerbird_core::id::{ProfileId, StepResultId, TitleId, UserId, WarningId};
use bowerbird_core::plugin::{
    ClientDownloadId, ClientState, DownloadFigures, DownloadFile, DownloadState, PartMetadata,
    ReleaseDates, TitleMetadata, TorrentFile,
};
use bowerbird_core::{
    CallContext, Caller, ErrorKind, Event, ExternalIds, InfoHash, Kind, OperationError, PartState,
    Points, Profile, RefusalCause, Registry, Release, Scope, TorrentHashes, WarningKind,
};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_rules::Profiles;
use bowerbird_wants::want::{self, NewWant};
use common::World;
use tokio::sync::{broadcast, watch};

const GB: u64 = 1_000_000_000;

#[derive(Debug, Clone, Copy)]
enum Of {
    Film,
    Episode,
    /// A season of three episodes, offered as a pack and as singles.
    Season,
}

/// The two Releases offered, best first.
fn names(of: Of) -> [&'static str; 2] {
    match of {
        Of::Film => [
            "Quillon.2019.1080p.WEB-DL-GROUP",
            "Quillon.2019.720p.WEB-DL-GROUP",
        ],
        Of::Episode => [
            "Ferrowind.S01E01.1080p.WEB-DL-GROUP",
            "Ferrowind.S01E01.720p.WEB-DL-GROUP",
        ],
        Of::Season => [
            "Ferrowind.S01.1080p.WEB-DL-GROUP",
            "Ferrowind.S01E01.1080p.WEB-DL-GROUP",
        ],
    }
}

fn release(name: &str, info_hash: Option<&InfoHash>) -> Release {
    Release {
        bytes: Some(4 * GB),
        info_hash: info_hash.cloned(),
        ..common::release_from("fake", name)
    }
}

fn ferrowind(of: Of) -> Arc<FakeMetadataSource> {
    let episodes = if matches!(of, Of::Season) { 3 } else { 1 };
    Arc::new(FakeMetadataSource {
        titles: vec![TitleMetadata {
            kind: Kind::Show,
            status: None,
            name: "Ferrowind".into(),
            year: Some(2021),
            ids: ExternalIds {
                tvdb_id: Some(900_001),
                ..ExternalIds::default()
            },
            parts: (1..=episodes)
                .map(|number| PartMetadata {
                    absolute: None,
                    running_minutes: None,
                    season: Some(1),
                    number: Some(number),
                    name: None,
                    release_dates: ReleaseDates {
                        air: Some("2021-03-04".into()),
                        ..ReleaseDates::default()
                    },
                    tvdb_id: None,
                })
                .collect(),
            poster: None,
            aliases: Vec::new(),
            original_name: None,
            overview: None,
            facts: Default::default(),
            orders: Vec::new(),
            language_names: Vec::new(),
        }],
    })
}

struct Offered {
    world: World,
    engine: Engine,
    title_id: TitleId,
    names: [&'static str; 2],
    feed: Arc<FakeFeed>,
    events: broadcast::Receiver<bowerbird_core::LoggedEvent>,
    plugins: Plugins,
    /// Saves the Profiles, as a Config save does.
    save: watch::Sender<Arc<BTreeMap<ProfileId, Profile>>>,
    /// `engine.points` as saved now.
    points: Arc<Mutex<Points>>,
}

/// A missing film or episode offered both of [`names`], each listed with `info_hash`;
/// nothing added yet.
async fn offered(of: Of, world: World, info_hash: Option<&InfoHash>) -> Offered {
    let found = names(of)
        .iter()
        .map(|name| release(name, info_hash))
        .collect();
    offered_with(of, world, found).await
}

/// A missing film or episode whose search finds `found`; nothing added yet.
async fn offered_with(of: Of, world: World, found: Vec<Release>) -> Offered {
    let names = names(of);
    let feed = FakeFeed::finding(found);
    let (save, read) = watch::channel(Arc::new(
        serde_json::from_value(serde_json::json!({
            "up": {
                "levels": [{ "resolution": "1080p" }, { "resolution": "720p" }],
                "choose_after": "0s",
            },
            "low": { "levels": [{ "resolution": "720p" }], "choose_after": "0s" },
            "high": { "levels": [{ "resolution": "1080p" }], "choose_after": "0s" },
            "also-up": {
                "levels": [{ "resolution": "1080p" }, { "resolution": "720p" }],
                "choose_after": "0s",
            },
        }))
        .unwrap(),
    ));
    let points = Arc::new(Mutex::new(Points::default()));
    let plugins = Plugins {
        metadata_source: ferrowind(of),
        indexers: common::indexers(vec![("fake", feed.clone())]),
        profiles: Profiles::new(read).with_points(Arc::new({
            let points = Arc::clone(&points);
            move || *points.lock().unwrap()
        })),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins.clone());
    let events = world.bus.subscribe();
    let title_id = match of {
        Of::Film => {
            let (want, _) = world
                .matched_film("Quillon", 2019, "up", PartState::Missing, None)
                .await;
            engine.search_title(want.title.id.clone()).await.unwrap();
            want.title.id
        }
        Of::Episode | Of::Season => {
            let bus = world.bus.clone();
            let want = world
                .store
                .call(move |c| {
                    let new = NewWant {
                        kind: Kind::Show,
                        name: "Ferrowind".into(),
                        year: Some(2021),
                        ids: ExternalIds::default(),
                        scope: Scope::default(),
                        profile_id: ProfileId::new("up"),
                    };
                    want::add(c, &bus, new, "local")
                })
                .await
                .unwrap();
            engine.pace().await;
            want.title.id
        }
    };
    Offered {
        world,
        engine,
        title_id,
        names,
        feed,
        events,
        plugins,
        save,
        points,
    }
}

fn id(n: usize) -> ClientDownloadId {
    ClientDownloadId::new(format!("fake-{n}"))
}

impl Offered {
    fn added(&self) -> Vec<String> {
        let added = self.world.client.added();
        added.into_iter().map(|release| release.name).collect()
    }

    async fn tick(&self) {
        self.engine.tick().await.unwrap();
    }

    /// A tick `seconds` on the wall clock from now: the daily search reads that clock.
    async fn tick_after(&self, seconds: i64) {
        self.engine.tick_at(common::now() + seconds).await.unwrap();
    }

    /// The first Download downloading `bytes_done` of 4 GB, or in `state`.
    fn status(&self, state: DownloadState, bytes_done: u64) {
        self.status_of(1, state, bytes_done);
    }

    /// The `n`th Download downloading `bytes_done` of 4 GB, or in `state`.
    fn status_of(&self, n: usize, state: DownloadState, bytes_done: u64) {
        let figures = DownloadFigures {
            bytes: Some(4 * GB),
            bytes_done: Some(bytes_done),
            ..DownloadFigures::default()
        };
        self.world.client.set_status(&id(n), state, 0.0, figures);
    }

    /// Each `download_replaced` since the last call: what, by what, cause and reason.
    fn replaced(&mut self) -> Vec<(String, String, RefusalCause, String)> {
        let mut replaced = Vec::new();
        while let Ok(logged) = self.events.try_recv() {
            if let Event::DownloadReplaced {
                release_name,
                replacement,
                cause,
                reason,
                ..
            } = logged.event
            {
                replaced.push((release_name, replacement, cause, reason));
            }
        }
        replaced
    }

    /// Each `release_refused` since the last call: Release name, cause and reason.
    fn refused(&mut self) -> Vec<(String, RefusalCause, String)> {
        let mut refused = Vec::new();
        while let Ok(logged) = self.events.try_recv() {
            if let Event::ReleaseRefused {
                release_name,
                cause,
                reason,
                ..
            } = logged.event
            {
                refused.push((release_name, cause, reason));
            }
        }
        refused
    }

    /// What `refusal_list` serves for the Title: Release name and reason, newest first.
    async fn refusal_list(&self) -> Vec<(String, String)> {
        let mut registry = Registry::default();
        bowerbird_engine::register(&mut registry, &self.engine, &self.world.store).unwrap();
        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        let listed = registry
            .call(
                context,
                "refusal_list",
                serde_json::json!({ "title_id": self.title_id }),
            )
            .await
            .unwrap();
        listed["refusals"]
            .as_array()
            .unwrap()
            .iter()
            .map(|refusal| {
                (
                    refusal["release_name"].as_str().unwrap().to_owned(),
                    refusal["reason"].as_str().unwrap().to_owned(),
                )
            })
            .collect()
    }

    async fn part_state(&self) -> PartState {
        let title_id = self.title_id.clone();
        let parts = self
            .world
            .store
            .call(move |c| want::parts(c, &title_id))
            .await
            .unwrap();
        parts[0].state
    }

    /// The first Release was refused for `cause` with `reason`, served as such, and the
    /// second is downloading in its place. The second then vanishes too, and a fresh search
    /// adds neither again.
    async fn assert_next_tried(&mut self, cause: RefusalCause, reason: &str) {
        let [first, second] = self.names;
        assert_eq!(
            self.refused(),
            [(first.to_owned(), cause, reason.to_owned())],
            "release_refused"
        );
        assert_eq!(
            self.refusal_list().await,
            [(first.to_owned(), reason.to_owned())],
            "refusal_list"
        );
        assert_eq!(self.added(), [first, second], "the next tried at once");
        assert_eq!(self.part_state().await, PartState::Downloading, "the next");

        let second_id = id(self.world.client.added().len());
        self.world.client.forget(&second_id);
        self.tick().await;
        let refused: Vec<_> = self.refused().into_iter().map(|(name, ..)| name).collect();
        assert_eq!(refused, [second], "the next failed too");
        self.engine
            .search_title(self.title_id.clone())
            .await
            .unwrap();
        self.tick().await;
        assert_eq!(self.added(), [first, second], "neither added again");
    }
}

const BOTH: [Of; 2] = [Of::Film, Of::Episode];

#[tokio::test]
async fn an_add_the_client_refuses_tries_the_next() {
    for of in BOTH {
        let mut offered = offered(of, World::new(), None).await;
        offered.world.client.fail_adds_of(
            offered.names[0],
            OperationError::new(
                ErrorKind::InvalidInput,
                "qBittorrent cannot read the torrent file",
            ),
        );
        offered.tick().await;
        assert_eq!(offered.world.client.removed(), [], "{of:?}: never added");
        offered
            .assert_next_tried(
                RefusalCause::NotAdded,
                "qBittorrent cannot read the torrent file",
            )
            .await;
    }
}

/// BEHAVIORS.md 7.4: a client that does not answer is shown as a problem, and the chosen Release
/// waits for it, refused for nothing and with no other taken, until it answers (#1003).
#[tokio::test]
async fn a_release_waits_out_a_client_that_does_not_answer() {
    for of in BOTH {
        let mut offered = offered(of, World::new(), None).await;
        let down = OperationError::new(ErrorKind::Unavailable, "connection refused");
        offered.world.client.fail_adds(Some(down.clone()));
        offered.world.client.fail_lists(Some(down));
        for _ in 0..3 {
            offered.tick().await;
        }
        let first = offered.names[0];
        let tries = offered.added();
        assert!(!tries.is_empty(), "{of:?}: the add was tried");
        assert!(tries.iter().all(|name| name == first), "{of:?}: {tries:?}");
        let open = offered
            .world
            .open_warnings(WarningKind::ClientUnavailable)
            .await;
        let reasons: Vec<_> = open.into_iter().map(|open| open.reason).collect();
        assert_eq!(reasons, [Some("connection refused".to_owned())], "{of:?}");
        assert_ne!(offered.part_state().await, PartState::Downloading, "{of:?}");

        offered.world.client.fail_adds(None);
        offered.world.client.fail_lists(None);
        offered.tick().await;
        offered.tick().await;
        let mut once = tries;
        once.push(first.to_owned());
        assert_eq!(offered.added(), once, "{of:?}: added once it answers");
        assert_eq!(offered.part_state().await, PartState::Downloading, "{of:?}");
        let open = offered
            .world
            .open_warnings(WarningKind::ClientUnavailable)
            .await;
        assert!(open.is_empty(), "{of:?}: {open:?}");
        assert_eq!(offered.refused(), [], "{of:?}");
        assert_eq!(offered.refusal_list().await, [], "{of:?}");
    }
}

#[tokio::test]
async fn a_download_vanished_from_the_client_tries_the_next() {
    for of in BOTH {
        let mut offered = offered(of, World::new(), None).await;
        offered.tick().await;
        offered.world.client.forget(&id(1));
        offered.tick().await;
        offered
            .assert_next_tried(
                RefusalCause::Vanished,
                "the Download is gone from the client",
            )
            .await;
    }
}

#[tokio::test]
async fn a_download_far_smaller_than_promised_tries_the_next() {
    for of in BOTH {
        let mut offered = offered(of, World::new(), None).await;
        offered.tick().await;
        // Under a quarter of the 4 GB promised.
        let file = DownloadFile {
            path: PathBuf::from(format!("/downloads/{}.mkv", offered.names[0])),
            bytes: 900_000_000,
        };
        offered.world.client.complete(&id(1), vec![file]);
        offered.tick().await;
        // Complete, and its Tracker Unmanaged: left in the client to seed (#1228).
        assert_eq!(offered.world.client.removed(), [], "{of:?}");
        offered
            .assert_next_tried(RefusalCause::Short, "900MB of 4GB")
            .await;
    }
}

const HOUR: Duration = Duration::from_secs(3_600);

/// A Download never got a byte in a day, another fitting Release known from its search:
/// that one replaces it, and the first is refused as not started. Time queued or paused in
/// the client does not count.
#[tokio::test]
async fn a_download_with_no_byte_in_a_day_is_replaced_by_one_known() {
    for of in BOTH {
        let mut offered = offered(of, World::new(), None).await;
        let [first, second] = offered.names;
        tokio::time::pause();
        offered.tick().await;
        // Polled through two days paused and two queued.
        for state in [DownloadState::Paused, DownloadState::Queued] {
            offered.status(state, 0);
            offered.tick().await;
            tokio::time::advance(48 * HOUR).await;
            offered.tick().await;
        }
        offered.status(DownloadState::Downloading, 0);
        offered.tick().await;
        tokio::time::advance(23 * HOUR).await;
        offered.tick().await;
        assert_eq!(offered.replaced(), [], "{of:?}: 23 hours downloading");
        assert_eq!(offered.added(), [first]);
        assert_eq!(offered.part_state().await, PartState::Downloading);

        tokio::time::advance(HOUR).await;
        offered.tick().await;
        assert_eq!(
            offered.replaced(),
            [(
                first.to_owned(),
                second.to_owned(),
                RefusalCause::NotStarted,
                "did not start in 24 hours".to_owned()
            )],
            "{of:?}"
        );
        assert_eq!(offered.world.client.removed(), [id(1)], "{of:?}");
        assert_eq!(offered.added(), [first, second], "{of:?}");
        assert_eq!(
            offered.refusal_list().await,
            [(first.to_owned(), "did not start in 24 hours".to_owned())]
        );
        assert_eq!(offered.part_state().await, PartState::Downloading);
        tokio::time::resume();
    }
}

/// Nothing else anywhere: the stuck Download stays and nothing is refused. Its daily search
/// looks again, and once that finds another, it is replaced.
#[tokio::test]
async fn a_download_stuck_with_nothing_else_stays_until_a_search_finds_one() {
    for of in BOTH {
        let only = vec![release(names(of)[0], None)];
        let mut offered = offered_with(of, World::new(), only).await;
        let [first, second] = offered.names;
        tokio::time::pause();
        offered.tick().await;
        offered.status(DownloadState::Downloading, 0);
        offered.tick().await;
        tokio::time::advance(30 * HOUR).await;
        offered.tick().await;
        let searches = offered.feed.searches();
        assert_eq!(searches, 1, "{of:?}: searched today already");

        offered.tick_after(25 * 3_600).await;
        assert_eq!(offered.feed.searches(), 2, "{of:?}: the next day's search");
        assert_eq!(offered.replaced(), [], "{of:?}");
        assert_eq!(offered.world.client.removed(), [], "{of:?}");
        assert_eq!(offered.refusal_list().await, [], "{of:?}");
        assert_eq!(offered.added(), [first]);

        offered
            .feed
            .find(vec![release(first, None), release(second, None)]);
        offered.tick_after(30 * 3_600).await;
        assert_eq!(offered.feed.searches(), 2, "{of:?}: once a day");
        assert_eq!(offered.added(), [first]);

        offered.tick_after(50 * 3_600).await;
        assert_eq!(offered.feed.searches(), 3, "{of:?}");
        let replaced: Vec<_> = (offered.replaced().into_iter())
            .map(|(what, by, cause, _)| (what, by, cause))
            .collect();
        assert_eq!(
            replaced,
            [(
                first.to_owned(),
                second.to_owned(),
                RefusalCause::NotStarted
            )],
            "{of:?}"
        );
        assert_eq!(offered.added(), [first, second], "{of:?}");
        tokio::time::resume();
    }
}

/// A Download 40% of the way with no progress since waits seven days, not six.
#[tokio::test]
async fn a_download_stalled_part_way_is_replaced_after_seven_days() {
    for of in BOTH {
        let mut offered = offered(of, World::new(), None).await;
        let [first, second] = offered.names;
        tokio::time::pause();
        offered.tick().await;
        offered.status(DownloadState::Downloading, GB);
        offered.tick().await;
        offered.status(DownloadState::Downloading, 16 * GB / 10);
        offered.tick().await;
        tokio::time::advance(6 * 24 * HOUR).await;
        offered.tick().await;
        assert_eq!(offered.replaced(), [], "{of:?}: 6 days");
        assert_eq!(offered.world.client.removed(), []);

        tokio::time::advance(24 * HOUR).await;
        offered.tick().await;
        assert_eq!(
            offered.replaced(),
            [(
                first.to_owned(),
                second.to_owned(),
                RefusalCause::Stalled,
                "stalled for 7 days".to_owned()
            )],
            "{of:?}"
        );
        assert_eq!(offered.world.client.removed(), [id(1)], "{of:?}");
        assert_eq!(offered.added(), [first, second]);
        tokio::time::resume();
    }
}

/// Stalled part way with nothing else anywhere, a Download keeps going past its seven days.
/// Once a search finds another, it is replaced.
#[tokio::test]
async fn a_download_stalled_part_way_with_nothing_else_stays_until_a_search_finds_one() {
    for of in BOTH {
        let only = vec![release(names(of)[0], None)];
        let mut offered = offered_with(of, World::new(), only).await;
        let [first, second] = offered.names;
        tokio::time::pause();
        offered.tick().await;
        offered.status(DownloadState::Downloading, GB);
        offered.tick().await;
        tokio::time::advance(8 * 24 * HOUR).await;
        offered.tick_after(25 * 3_600).await;
        assert_eq!(offered.feed.searches(), 2, "{of:?}: the next day's search");
        assert_eq!(offered.replaced(), [], "{of:?}");
        assert_eq!(offered.world.client.removed(), [], "{of:?}");
        assert_eq!(offered.refusal_list().await, [], "{of:?}");

        offered
            .feed
            .find(vec![release(first, None), release(second, None)]);
        offered.tick_after(50 * 3_600).await;
        let replaced: Vec<_> = (offered.replaced().into_iter())
            .map(|(what, by, cause, _)| (what, by, cause))
            .collect();
        assert_eq!(
            replaced,
            [(first.to_owned(), second.to_owned(), RefusalCause::Stalled)],
            "{of:?}"
        );
        assert_eq!(offered.world.client.removed(), [id(1)], "{of:?}");
        assert_eq!(offered.added(), [first, second], "{of:?}");
        tokio::time::resume();
    }
}

/// A Release given up on is not taken when a Feed brings it again; a fresh one from the
/// same Feed is.
#[tokio::test]
async fn a_release_given_up_on_is_not_taken_from_a_feed() {
    for of in BOTH {
        let mut offered = offered(of, World::new(), None).await;
        let [first, second] = offered.names;
        offered.tick().await;
        offered.world.client.forget(&id(1));
        offered.tick().await;
        offered.world.client.forget(&id(2));
        offered.tick().await;
        let refused: Vec<_> = offered
            .refused()
            .into_iter()
            .map(|(name, ..)| name)
            .collect();
        assert_eq!(refused, [first, second], "{of:?}");

        let feed = FakeFeed::new(true);
        let plugins = Plugins {
            indexers: common::indexers(vec![("fake", feed.clone())]),
            ..offered.plugins.clone()
        };
        let engine = offered.world.engine(offered.world.settings(), plugins);
        let start = common::now();
        engine.follow(start).await;
        let poll = async |at: i64, releases: Vec<Release>| {
            feed.publish(releases);
            engine.follow(at).await;
            engine.tick_at(at).await.unwrap();
            engine.tick_at(at).await.unwrap();
        };
        poll(
            start + 60,
            vec![release(first, None), release(second, None)],
        )
        .await;
        assert_eq!(offered.added(), [first, second], "{of:?}: neither again");
        let fresh = first.replace("-GROUP", "-OTHER");
        poll(start + 120, vec![release(&fresh, None)]).await;
        assert_eq!(offered.added(), [first, second, &fresh], "{of:?}");
    }
}

/// A Download with no byte for over an hour: its Want reads `not_started` in want_get, and
/// `stalled` once it got some bytes and stopped again.
#[tokio::test]
async fn a_want_whose_download_has_no_byte_reads_not_started() {
    for of in BOTH {
        let offered = offered(of, World::new(), None).await;
        let registry = (offered.world).registry_with(&offered.plugins.profiles, &offered.engine);
        let title_id = offered.title_id.clone();
        let want = (offered.world.store)
            .call(move |c| want::of_title(c, &title_id))
            .await
            .unwrap()
            .unwrap();
        let state = async || {
            let context = CallContext {
                caller: Caller::User(UserId::generate()),
            };
            let input = serde_json::json!({ "want_id": want.id });
            let got = registry.call(context, "want_get", input).await.unwrap();
            got["want"]["state"].as_str().unwrap().to_owned()
        };
        tokio::time::pause();
        offered.tick().await;
        offered.status(DownloadState::Downloading, 0);
        offered.tick().await;
        assert_eq!(state().await, "downloading", "{of:?}");
        tokio::time::advance(HOUR + HOUR / 2).await;
        offered.tick().await;
        assert_eq!(state().await, "not_started", "{of:?}");

        offered.status(DownloadState::Downloading, GB);
        offered.tick().await;
        assert_eq!(state().await, "downloading", "{of:?}: bytes came");
        tokio::time::advance(2 * HOUR).await;
        offered.tick().await;
        assert_eq!(state().await, "stalled", "{of:?}");
        tokio::time::resume();
    }
}

/// #1878: a stuck Download's Parts count under its word, never as downloading, and
/// `download_list` serves its `stuck`, so every page reads one word.
#[tokio::test]
async fn a_stuck_downloads_parts_count_under_its_word_and_download_list_serves_it() {
    for of in BOTH {
        let offered = offered(of, World::new(), None).await;
        let registry = (offered.world).registry_with(&offered.plugins.profiles, &offered.engine);
        let title_id = offered.title_id.clone();
        let want = (offered.world.store)
            .call(move |c| want::of_title(c, &title_id))
            .await
            .unwrap()
            .unwrap();
        let call = async |name: &str, input: serde_json::Value| {
            let context = CallContext {
                caller: Caller::User(UserId::generate()),
            };
            registry.call(context, name, input).await.unwrap()
        };
        let read = async || {
            let got = call("want_get", serde_json::json!({ "want_id": want.id })).await;
            let progress = &got["want"]["progress"];
            let listed = call("download_list", serde_json::json!({})).await;
            (
                progress["downloading"].as_u64(),
                progress["not_started"].as_u64(),
                progress["stalled"].as_u64(),
                listed["items"][0]["stuck"]["kind"]
                    .as_str()
                    .map(str::to_owned),
            )
        };
        tokio::time::pause();
        offered.tick().await;
        offered.status(DownloadState::Downloading, 0);
        offered.tick().await;
        assert_eq!(read().await, (Some(1), Some(0), Some(0), None), "{of:?}");
        tokio::time::advance(HOUR + HOUR / 2).await;
        offered.tick().await;
        let not_started = Some("not_started".to_owned());
        assert_eq!(
            read().await,
            (Some(0), Some(1), Some(0), not_started),
            "{of:?}"
        );

        offered.status(DownloadState::Downloading, GB);
        offered.tick().await;
        tokio::time::advance(2 * HOUR).await;
        offered.tick().await;
        let stalled = Some("stalled".to_owned());
        assert_eq!(read().await, (Some(0), Some(0), Some(1), stalled), "{of:?}");
        tokio::time::resume();
    }
}

/// #1989: a Download paused or in error in the client reads that word on its Want, and its
/// Parts count under it, as `download_list` serves the Download.
#[tokio::test]
async fn a_paused_or_failed_downloads_want_reads_its_word() {
    for of in BOTH {
        let offered = offered(of, World::new(), None).await;
        let registry = (offered.world).registry_with(&offered.plugins.profiles, &offered.engine);
        let title_id = offered.title_id.clone();
        let want = (offered.world.store)
            .call(move |c| want::of_title(c, &title_id))
            .await
            .unwrap()
            .unwrap();
        let call = async |name: &str, input: serde_json::Value| {
            let context = CallContext {
                caller: Caller::User(UserId::generate()),
            };
            registry.call(context, name, input).await.unwrap()
        };
        let read = async || {
            let got = call("want_get", serde_json::json!({ "want_id": want.id })).await;
            let progress = &got["want"]["progress"];
            let listed = call("download_list", serde_json::json!({})).await;
            (
                got["want"]["state"].as_str().map(str::to_owned),
                progress["downloading"].as_u64(),
                progress["paused"].as_u64(),
                progress["error"].as_u64(),
                listed["items"][0]["state"].as_str().map(str::to_owned),
            )
        };
        let word = |word: &str| Some(word.to_owned());
        tokio::time::pause();
        offered.tick().await;
        offered.status(DownloadState::Paused, GB);
        offered.tick().await;
        let paused = (word("paused"), Some(0), Some(1), Some(0), word("paused"));
        assert_eq!(read().await, paused, "{of:?}");

        offered.status(DownloadState::Error, GB);
        offered.tick().await;
        let error = (word("error"), Some(0), Some(0), Some(1), word("error"));
        assert_eq!(read().await, error, "{of:?}");

        offered.status(DownloadState::Downloading, 2 * GB);
        offered.tick().await;
        let running = (
            word("downloading"),
            Some(1),
            Some(0),
            Some(0),
            word("downloading"),
        );
        assert_eq!(read().await, running, "{of:?}");
        tokio::time::resume();
    }
}

/// #2047: one Download in error opens the client's Warning, yet only its own Want reads
/// Error. The client answers, so another Want downloading reads Downloading, not Client down.
/// Mutation: `want::client_down` true for any open `client_unavailable`: Client down.
#[tokio::test]
async fn one_download_in_error_leaves_every_other_want_its_own_word() {
    let other = "Brasswick.2020.1080p.WEB-DL-GROUP";
    let mut found: Vec<Release> = names(Of::Film).iter().map(|n| release(n, None)).collect();
    found.push(release(other, None));
    let offered = offered_with(Of::Film, World::new(), found).await;
    offered.tick().await;
    offered.status(DownloadState::Error, GB);
    offered.tick().await;
    let (want, _) = offered
        .world
        .matched_film("Brasswick", 2020, "up", PartState::Missing, None)
        .await;
    offered.engine.search_title(want.title.id).await.unwrap();
    offered.tick().await;
    assert_eq!(offered.added(), [offered.names[0], other]);
    let figures = DownloadFigures {
        bytes: Some(4 * GB),
        bytes_done: Some(GB),
        ..DownloadFigures::default()
    };
    (offered.world.client).set_status(&id(2), DownloadState::Downloading, 0.25, figures);
    offered.tick().await;
    let (_, state, _) = offered.client_warning().await.unwrap();
    assert_eq!(state, Some(ClientState::Error));

    let registry = (offered.world).registry_with(&offered.plugins.profiles, &offered.engine);
    let context = CallContext {
        caller: Caller::User(UserId::generate()),
    };
    let listed = registry
        .call(context, "want_list", serde_json::json!({}))
        .await
        .unwrap();
    let mut states: Vec<_> = (listed["items"].as_array().unwrap().iter())
        .map(|item| {
            let name = item["title"]["name"].as_str().unwrap().to_owned();
            (name, item["state"].as_str().unwrap().to_owned())
        })
        .collect();
    states.sort();
    assert_eq!(
        states,
        [
            ("Brasswick".to_owned(), "downloading".to_owned()),
            ("Quillon".to_owned(), "error".to_owned()),
        ]
    );
}

/// #2025: the client's why of a Stuck Download, such as its Tracker's error, is served with
/// its `stuck`. The client is asked once a poll, only while it is shown Stuck; a page read
/// asks nothing.
// Mutation: `why_stuck` asking every Download in the poll fails the first count; `keep_progress`
// dropping `why` fails the served reason.
#[tokio::test]
async fn a_stuck_download_serves_the_clients_why_asked_once_a_poll() {
    let offered = offered(Of::Film, World::new(), None).await;
    let registry = (offered.world).registry_with(&offered.plugins.profiles, &offered.engine);
    let client = &offered.world.client;
    let listed = async || {
        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        let got = (registry
            .call(context, "download_list", serde_json::json!({}))
            .await)
            .unwrap();
        got["items"][0]["stuck"]["reason"]
            .as_str()
            .map(str::to_owned)
    };
    client.set_stuck_reason(&id(1), "Tracker: Host is unreachable");
    tokio::time::pause();
    offered.tick().await;
    offered.status(DownloadState::Downloading, 0);
    offered.tick().await;
    offered.tick().await;
    assert_eq!(client.why_stuck_asked(), [], "not stuck yet");

    tokio::time::advance(HOUR + HOUR / 2).await;
    offered.tick().await;
    assert_eq!(
        listed().await,
        None,
        "shown Stuck this poll: asked at the next"
    );
    offered.tick().await;
    offered.tick().await;
    assert_eq!(client.why_stuck_asked(), [id(1), id(1)], "once a poll");
    let why = Some("Tracker: Host is unreachable".to_owned());
    assert_eq!(listed().await, why);
    assert_eq!(
        client.why_stuck_asked().len(),
        2,
        "a page read asks nothing"
    );

    client.set_down(Some(OperationError::new(ErrorKind::Unavailable, "down")));
    offered.tick().await;
    client.set_down(None);
    assert_eq!(listed().await, why, "kept while the client does not answer");

    offered.status(DownloadState::Downloading, GB);
    offered.tick().await;
    offered.tick().await;
    assert_eq!(listed().await, None, "bytes came");
    let asked = client.why_stuck_asked().len();
    offered.tick().await;
    assert_eq!(client.why_stuck_asked().len(), asked, "no longer asked");
    tokio::time::resume();
}

/// A restart keeps the time a Download has been stuck: it is read back from the store.
#[tokio::test]
async fn a_restart_keeps_how_long_a_download_has_been_stuck() {
    for of in BOTH {
        let mut offered = offered(of, World::new(), None).await;
        let [first, second] = offered.names;
        tokio::time::pause();
        offered.tick().await;
        offered.status(DownloadState::Downloading, 0);
        offered.tick().await;
        tokio::time::advance(20 * HOUR).await;
        offered.tick().await;
        offered.engine = (offered.world).engine(offered.world.settings(), offered.plugins.clone());
        tokio::time::advance(4 * HOUR).await;
        offered.tick_after(4 * 3_600).await;
        let replaced: Vec<_> = (offered.replaced().into_iter())
            .map(|(what, by, ..)| (what, by))
            .collect();
        assert_eq!(replaced, [(first.to_owned(), second.to_owned())], "{of:?}");
        tokio::time::resume();
    }
}

/// Ten Releases refused in a row stop nothing: the Part is searched again each time, and
/// the eleventh, a good one, is taken.
#[tokio::test]
async fn ten_refusals_in_a_row_and_the_eleventh_is_taken() {
    for of in BOTH {
        // Ten 1080p, all refused, before the one 720p.
        let [best, good] = names(of).map(|name| name.trim_end_matches("-GROUP"));
        let mut all: Vec<String> = (0..10).map(|n| format!("{best}-GROUP{n}")).collect();
        all.push(format!("{good}-GROUP"));
        let found = all.iter().map(|name| release(name, None)).collect();
        let offered = offered_with(of, World::new(), found).await;
        for name in &all[..10] {
            offered.world.client.fail_adds_of(
                name,
                OperationError::new(ErrorKind::InvalidInput, "qBittorrent refused it"),
            );
        }
        for _ in 0..11 {
            offered.tick().await;
        }
        let added = offered.added();
        assert_eq!(added.len(), 11, "{of:?}: each tried once: {added:?}");
        assert_eq!(added.last(), all.last(), "{of:?}");
        assert_eq!(offered.refusal_list().await.len(), 10, "{of:?}");
        assert_eq!(offered.part_state().await, PartState::Downloading, "{of:?}");
    }
}

/// qBittorrent answers an add before it lists the torrent; a status call in between finds
/// nothing. That Download has not vanished.
#[tokio::test]
async fn a_download_not_yet_listed_after_its_add_has_not_vanished() {
    for of in BOTH {
        let mut offered = offered(of, World::new(), None).await;
        tokio::time::pause();
        offered.world.client.add_unlisted(true);
        offered.tick().await;
        tokio::time::advance(Duration::from_secs(30)).await;
        offered.tick().await;
        assert_eq!(offered.refused(), [], "{of:?}: 30 s unlisted");
        assert_eq!(offered.added(), [offered.names[0]]);

        offered.world.client.set_status(
            &id(1),
            DownloadState::Downloading,
            0.1,
            DownloadFigures::default(),
        );
        tokio::time::advance(Duration::from_secs(60)).await;
        offered.tick().await;
        assert_eq!(offered.refused(), [], "{of:?}: listed, so downloading");
        assert_eq!(offered.part_state().await, PartState::Downloading);

        // Listed once, then missing: vanished at once.
        offered.world.client.forget(&id(1));
        offered.world.client.add_unlisted(false);
        offered.tick().await;
        offered
            .assert_next_tried(
                RefusalCause::Vanished,
                "the Download is gone from the client",
            )
            .await;
        tokio::time::resume();
    }
}

#[tokio::test]
async fn a_download_never_listed_for_a_minute_has_vanished() {
    for of in BOTH {
        let mut offered = offered(of, World::new(), None).await;
        tokio::time::pause();
        offered.world.client.add_unlisted(true);
        offered.tick().await;
        tokio::time::advance(Duration::from_secs(59)).await;
        offered.tick().await;
        assert_eq!(offered.refused(), [], "{of:?}: 59 s unlisted");

        offered.world.client.add_unlisted(false);
        tokio::time::advance(Duration::from_secs(1)).await;
        offered.tick().await;
        offered
            .assert_next_tried(
                RefusalCause::Vanished,
                "the Download is gone from the client",
            )
            .await;
        tokio::time::resume();
    }
}

/// A v1 torrent file with one made-up file in it.
fn torrent_file() -> TorrentFile {
    let mut file = b"d4:infod6:lengthi12e4:name5:a.mkv12:piece lengthi16384e6:pieces20:".to_vec();
    file.extend_from_slice(&[7; 20]);
    file.extend_from_slice(b"ee");
    TorrentFile(file)
}

#[tokio::test]
async fn a_torrent_file_other_than_the_listed_one_tries_the_next() {
    let other: InfoHash = "000102030405060708090a0b0c0d0e0f10111213".parse().unwrap();
    for of in BOTH {
        let mut offered = offered(of, World::new(), Some(&other)).await;
        let [first, second] = offered.names;
        offered
            .feed
            .torrents
            .lock()
            .unwrap()
            .insert(first.to_owned(), torrent_file());
        offered.tick().await;
        let reason = "the file is not the torrent that was listed";
        assert_eq!(
            offered.refused(),
            [(
                first.to_owned(),
                RefusalCause::WrongTorrent,
                reason.to_owned()
            )],
            "{of:?}: one release_refused"
        );
        assert_eq!(
            offered.added(),
            [second],
            "{of:?}: never sent, the next tried"
        );
        assert_eq!(offered.part_state().await, PartState::Downloading, "{of:?}");
    }
}

#[tokio::test]
async fn a_torrent_file_matching_the_listed_hash_is_added() {
    let file = torrent_file();
    let listed = TorrentHashes::of(&file.0).unwrap().best().clone();
    for of in BOTH {
        let mut offered = offered(of, World::new(), Some(&listed)).await;
        let first = offered.names[0];
        offered
            .feed
            .torrents
            .lock()
            .unwrap()
            .insert(first.to_owned(), file.clone());
        offered.tick().await;
        assert_eq!(offered.refused(), [], "{of:?}");
        assert_eq!(offered.added(), [first], "{of:?}");
    }
}

/// What a build before #1055 wrote when the Releases refused in a row reached its limit:
/// the Title's Parts `needs_help`, and a `needs help` step naming the newest first.
fn stopped_as_before(
    c: &mut rusqlite::Connection,
    title_id: &TitleId,
    newest: &str,
) -> Result<(), bowerbird_store::StoreError> {
    c.execute(
        "UPDATE part SET body = json_set(body, '$.state', 'needs_help') WHERE title_id = ?1",
        [title_id.as_str()],
    )?;
    let detail = serde_json::json!({"name": "needs_help", "release_names": [newest, "older"]});
    let id = StepResultId::generate();
    c.execute(
        "INSERT INTO step_result (id, job_id, body)
         SELECT ?1, job_id, json_set(body, '$.id', ?1, '$.step', 'needs help',
             '$.outcome', 'failed', '$.detail', json(?2))
         FROM step_result WHERE job_id = (SELECT max(job_id) FROM refusal) LIMIT 1",
        (id.as_str(), detail.to_string()),
    )?;
    Ok(())
}

/// An old store's Part stopped as needs help after too many refusals goes back to work at
/// the first round, and its next search takes a Release not refused.
#[tokio::test]
async fn a_part_an_old_build_stopped_after_refusals_goes_back_to_work() {
    for of in BOTH {
        let offered = offered(of, World::new(), None).await;
        for name in offered.names {
            let error = OperationError::new(ErrorKind::InvalidInput, "qBittorrent refused it");
            offered.world.client.fail_adds_of(name, error);
        }
        offered.tick().await;
        assert_eq!(offered.refusal_list().await.len(), 2, "{of:?}");
        let (title_id, newest) = (offered.title_id.clone(), offered.names[1]);
        (offered.world.store)
            .call(move |c| stopped_as_before(c, &title_id, newest))
            .await
            .unwrap();
        assert_eq!(offered.part_state().await, PartState::NeedsHelp);

        let restarted = (offered.world).engine(offered.world.settings(), offered.plugins.clone());
        restarted.tick().await.unwrap();
        assert_eq!(offered.part_state().await, PartState::Missing, "{of:?}");
        let fresh = format!("{}-FRESH", names(of)[0]);
        offered.feed.find(vec![release(&fresh, None)]);
        restarted
            .search_title(offered.title_id.clone())
            .await
            .unwrap();
        restarted.tick().await.unwrap();
        assert_eq!(offered.added().last(), Some(&fresh), "{of:?}");
        assert_eq!(offered.part_state().await, PartState::Downloading);
    }
}

/// A season pack not started in a day is replaced only by singles covering every episode it
/// still owes. Singles for two of three replace nothing; once the third is found, the pack
/// is refused and all three start.
#[tokio::test]
async fn a_stuck_pack_is_replaced_once_singles_cover_every_episode() {
    let single = |n: u32| format!("Ferrowind.S01E0{n}.1080p.WEB-DL-GROUP");
    let pack = names(Of::Season)[0];
    let two = [
        release(pack, None),
        release(&single(1), None),
        release(&single(2), None),
    ];
    let mut offered = offered_with(Of::Season, World::new(), two.to_vec()).await;
    tokio::time::pause();
    offered.tick().await;
    assert_eq!(offered.added(), [pack], "a full season wins");
    offered.status(DownloadState::Downloading, 0);
    offered.tick().await;
    tokio::time::advance(30 * HOUR).await;
    offered.tick_after(25 * 3_600).await;
    assert_eq!(offered.feed.searches(), 2, "the next day's search");
    assert_eq!(offered.replaced(), [], "two of three");
    assert_eq!(offered.world.client.removed(), []);
    assert_eq!(offered.refusal_list().await, []);

    let mut three = two.to_vec();
    three.push(release(&single(3), None));
    offered.feed.find(three);
    offered.tick_after(50 * 3_600).await;
    let replaced: Vec<_> = (offered.replaced().into_iter())
        .map(|(what, _, cause, _)| (what, cause))
        .collect();
    assert_eq!(replaced, [(pack.to_owned(), RefusalCause::NotStarted)]);
    assert_eq!(offered.world.client.removed(), [id(1)]);
    // The episodes the replacement does not hold start in Jobs of their own, next round.
    offered.tick().await;
    let mut added = offered.added();
    added.sort();
    assert_eq!(added, [pack.to_owned(), single(1), single(2), single(3)]);
    // They judged what the replaced Job found, and say so, not the Feed (#1339).
    let searched: Vec<(String, String, bool)> = offered
        .world
        .store
        .call(|c| {
            let mut statement = c.prepare(
                "SELECT json_extract(body, '$.step'), json_extract(body, '$.reason'),
                     json_extract(body, '$.detail.feed') FROM step_result
                 WHERE json_extract(body, '$.detail.name') = 'searched'
                     AND json_extract(body, '$.step') NOT LIKE 'indexer %'",
            )?;
            let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)));
            Ok(rows?.collect::<Result<_, _>>()?)
        })
        .await
        .unwrap();
    assert_eq!(searched.len(), 2, "{searched:?}");
    for (step, reason, feed) in searched {
        assert!(step.starts_with("job "), "{step}");
        assert_eq!(
            (reason.as_str(), feed),
            ("3 Releases another Job found", false)
        );
    }
    tokio::time::resume();
}

impl Offered {
    /// Each Release whose link the Indexer was asked for, in order.
    fn fetched(&self) -> Vec<String> {
        self.feed.fetched.lock().unwrap().clone()
    }

    /// The open `client_unavailable`: its id, Client state and reason.
    async fn client_warning(&self) -> Option<(WarningId, Option<ClientState>, String)> {
        let mut open = self
            .world
            .open_warnings(WarningKind::ClientUnavailable)
            .await
            .into_iter();
        let found = open.next();
        assert!(open.next().is_none(), "one at most");
        found.map(|w| (w.id, w.client, w.reason.unwrap_or_default()))
    }
}

/// #1115: a client that will not add is at fault, not the Release. Nothing is refused, one
/// Warning stays open while it lasts, and once the client adds again the same Release goes
/// in. #1157: only the add that found it refusing fetched the file before ten minutes passed.
#[tokio::test]
async fn a_client_that_will_not_add_refuses_no_release() {
    for of in BOTH {
        let mut offered = offered(of, World::new(), None).await;
        tokio::time::pause();
        let not_added = OperationError::new(
            ErrorKind::Unavailable,
            "qBittorrent did not add the torrent",
        )
        .client_state(ClientState::Error);
        offered.world.client.fail_adds(Some(not_added));
        offered.tick().await;
        let (raised, state, reason) = offered.client_warning().await.unwrap();
        assert_eq!(state, Some(ClientState::Error), "{of:?}");
        assert_eq!(reason, "qBittorrent did not add the torrent", "{of:?}");
        for _ in 0..5 {
            tokio::time::advance(Duration::from_secs(30)).await;
            offered.tick().await;
        }
        assert_eq!(offered.refused(), [], "{of:?}");
        assert_eq!(offered.refusal_list().await, [], "{of:?}");
        let (open, ..) = offered.client_warning().await.unwrap();
        assert_eq!(open, raised, "{of:?}: never closed between rounds");

        assert_eq!(offered.fetched(), [offered.names[0]], "{of:?}");

        offered.world.client.fail_adds(None);
        offered.tick().await;
        assert_eq!(
            offered.fetched().len(),
            1,
            "{of:?}: waits out the ten minutes"
        );
        offered.tick_after(601).await;
        offered.tick_after(602).await;
        let added = offered.added();
        assert_eq!(added.len(), 2, "{of:?}: refused once, then added");
        assert!(added.iter().all(|name| name == offered.names[0]), "{of:?}");
        assert_eq!(offered.fetched().len(), 2, "{of:?}");
        assert_eq!(offered.part_state().await, PartState::Downloading, "{of:?}");
        assert_eq!(offered.client_warning().await, None, "{of:?}");
        assert_eq!(offered.refused(), [], "{of:?}");
        tokio::time::resume();
    }
}

/// #1157: a Job that chose its Release while the client was down fetches the torrent file
/// only once the client answers again, and adds it.
#[tokio::test]
async fn a_waiting_job_fetches_nothing_while_the_client_is_down() {
    for of in BOTH {
        let world = World::new();
        let down = OperationError::new(ErrorKind::Unavailable, "connection refused");
        world.client.fail_adds(Some(down.clone()));
        world.client.fail_lists(Some(down));
        // An earlier round found the client down.
        let earlier = world.engine(world.settings(), world.plugins());
        earlier.tick().await.unwrap();
        let offered = offered(of, world, None).await;
        assert!(offered.client_warning().await.is_some(), "{of:?}");
        for _ in 0..3 {
            offered.tick().await;
        }
        assert_eq!(offered.fetched(), Vec::<String>::new(), "{of:?}");
        assert_eq!(offered.added(), Vec::<String>::new(), "{of:?}");

        offered.world.client.fail_adds(None);
        offered.world.client.fail_lists(None);
        offered.tick().await;
        offered.tick().await;
        let first = offered.names[0];
        assert_eq!(
            offered.fetched(),
            [first],
            "{of:?}: once, after it answered"
        );
        assert_eq!(offered.added(), [first], "{of:?}");
        assert_eq!(offered.part_state().await, PartState::Downloading, "{of:?}");
        assert_eq!(offered.client_warning().await, None, "{of:?}");
    }
}

/// #1157: a client that turns down adds (`error`) is not asked again, nor the Indexer for
/// the file, every round: the Job waits ten minutes, then fetches once and adds.
#[tokio::test]
async fn a_waiting_job_fetches_once_after_the_client_adds_again() {
    for of in BOTH {
        let offered = offered(of, World::new(), None).await;
        let not_added = OperationError::new(
            ErrorKind::Unavailable,
            "qBittorrent did not add the torrent",
        )
        .client_state(ClientState::Error);
        offered.world.client.fail_adds(Some(not_added));
        offered.tick().await;
        let first = offered.names[0];
        assert_eq!(offered.fetched(), [first], "{of:?}: the add that found it");
        for _ in 0..3 {
            offered.tick().await;
        }
        assert_eq!(
            offered.fetched(),
            [first],
            "{of:?}: no fetch while it refuses"
        );
        assert_eq!(offered.added(), [first], "{of:?}");

        offered.world.client.fail_adds(None);
        offered.tick_after(601).await;
        offered.tick_after(602).await;
        assert_eq!(
            offered.fetched(),
            [first, first],
            "{of:?}: once more, after"
        );
        assert_eq!(offered.added(), [first, first], "{of:?}");
        assert_eq!(offered.part_state().await, PartState::Downloading, "{of:?}");
        assert_eq!(offered.client_warning().await, None, "{of:?}");
    }
}

/// #1157: a Download the client stopped on its own error holds back no other Job: only a
/// client that is down or turning down adds does.
#[tokio::test]
async fn a_stopped_download_holds_back_no_other_job() {
    let other = "Brasswick.2020.1080p.WEB-DL-GROUP";
    let mut found: Vec<Release> = names(Of::Film).iter().map(|n| release(n, None)).collect();
    found.push(release(other, None));
    let offered = offered_with(Of::Film, World::new(), found).await;
    offered.tick().await;
    offered.status(DownloadState::Error, GB);
    offered.tick().await;
    let (_, state, _) = offered.client_warning().await.unwrap();
    assert_eq!(state, Some(ClientState::Error));

    let (want, _) = offered
        .world
        .matched_film("Brasswick", 2020, "up", PartState::Missing, None)
        .await;
    offered.engine.search_title(want.title.id).await.unwrap();
    offered.tick().await;
    assert_eq!(offered.fetched(), [offered.names[0], other]);
    assert_eq!(offered.added(), [offered.names[0], other]);
}

/// #1115: a Download the client stops on its own error (a full disk, a save path it cannot
/// write) waits for a person and refuses nothing; once the client runs it again, the
/// Warning closes.
#[tokio::test]
async fn a_download_the_client_stops_on_its_own_error_waits() {
    for of in BOTH {
        let mut offered = offered(of, World::new(), None).await;
        tokio::time::pause();
        offered.tick().await;
        offered.status(DownloadState::Error, GB);
        offered.tick().await;
        let (raised, state, reason) = offered.client_warning().await.unwrap();
        assert_eq!(state, Some(ClientState::Error), "{of:?}");
        assert!(reason.contains(offered.names[0]), "{of:?}: {reason}");
        // Far past both replace limits: time stopped in the client is not stuck.
        for _ in 0..3 {
            tokio::time::advance(10 * 24 * HOUR).await;
            offered.tick().await;
        }
        assert_eq!(offered.refused(), [], "{of:?}");
        assert_eq!(offered.world.client.removed(), [], "{of:?}");
        assert_eq!(offered.added(), [offered.names[0]], "{of:?}");
        assert_eq!(offered.part_state().await, PartState::Downloading, "{of:?}");
        let (open, ..) = offered.client_warning().await.unwrap();
        assert_eq!(open, raised, "{of:?}: never closed between rounds");

        offered.status(DownloadState::Downloading, 2 * GB);
        offered.tick().await;
        assert_eq!(offered.client_warning().await, None, "{of:?}");
        tokio::time::resume();
    }
}

impl Offered {
    /// A round `minutes` after `start`.
    async fn tick_minutes_after(&self, start: i64, minutes: i64) {
        tokio::time::advance(Duration::from_secs(60)).await;
        self.engine.tick_at(start + minutes * 60).await.unwrap();
    }

    /// How many `client_unavailable` were raised and closed since the last call.
    fn client_warnings(&mut self) -> (usize, usize) {
        let (mut raised, mut closed) = (0, 0);
        while let Ok(logged) = self.events.try_recv() {
            match logged.event {
                Event::WarningRaised { warning }
                    if warning.kind == WarningKind::ClientUnavailable =>
                {
                    raised += 1;
                }
                Event::WarningClosed { warning }
                    if warning.kind == WarningKind::ClientUnavailable =>
                {
                    closed += 1;
                }
                _ => {}
            }
        }
        (raised, closed)
    }

    async fn cancel(&self) {
        let (bus, title_id) = (self.world.bus.clone(), self.title_id.clone());
        self.world
            .store
            .call(move |c| {
                let want = want::of_title(c, &title_id)?.unwrap();
                want::cancel(c, &bus, &want.id, "local")
            })
            .await
            .unwrap();
    }
}

fn adds_turned_down() -> OperationError {
    OperationError::new(
        ErrorKind::Unavailable,
        "qBittorrent did not add the torrent",
    )
    .client_state(ClientState::Error)
}

/// #1174: an hour of turned-down adds is one Warning, never closed in between; the Job
/// tries every ten minutes, and the add that works closes the Warning once.
#[tokio::test]
async fn one_warning_while_the_client_turns_down_adds_for_an_hour() {
    for of in BOTH {
        let mut offered = offered(of, World::new(), None).await;
        tokio::time::pause();
        offered.world.client.fail_adds(Some(adds_turned_down()));
        let start = common::now();
        for minute in 0..=60 {
            offered.tick_minutes_after(start, minute).await;
        }
        assert_eq!(offered.client_warnings(), (1, 0), "{of:?}");
        assert_eq!(
            offered.fetched().len(),
            7,
            "{of:?}: at 0, 10, .. 60 minutes"
        );

        offered.world.client.fail_adds(None);
        for minute in 61..=71 {
            offered.tick_minutes_after(start, minute).await;
        }
        assert_eq!(offered.fetched().len(), 8, "{of:?}");
        assert_eq!(offered.part_state().await, PartState::Downloading, "{of:?}");
        assert_eq!(offered.client_warnings(), (0, 1), "{of:?}");
        assert_eq!(offered.client_warning().await, None, "{of:?}");
        tokio::time::resume();
    }
}

/// #1174: the Warning closes at the round after its last waiting Job is canceled.
#[tokio::test]
async fn the_warning_closes_once_no_job_waits_on_the_client() {
    for of in BOTH {
        let mut offered = offered(of, World::new(), None).await;
        tokio::time::pause();
        offered.world.client.fail_adds(Some(adds_turned_down()));
        let start = common::now();
        for minute in 0..=25 {
            offered.tick_minutes_after(start, minute).await;
        }
        assert_eq!(offered.client_warnings(), (1, 0), "{of:?}");
        offered.cancel().await;
        offered.tick_minutes_after(start, 26).await;
        assert_eq!(offered.client_warnings(), (0, 1), "{of:?}");
        assert_eq!(offered.client_warning().await, None, "{of:?}");
        assert_eq!(offered.fetched().len(), 3, "{of:?}");
        tokio::time::resume();
    }
}

/// #1174: a restart forgets the turned-down add. Its first round tries once at once, the
/// Warning stays the same one, and the ten minutes count from that try.
#[tokio::test]
async fn a_restart_tries_once_and_keeps_the_warning() {
    for of in BOTH {
        let mut offered = offered(of, World::new(), None).await;
        tokio::time::pause();
        offered.world.client.fail_adds(Some(adds_turned_down()));
        let start = common::now();
        offered.tick_minutes_after(start, 0).await;
        offered.tick_minutes_after(start, 1).await;
        let (raised, ..) = offered.client_warning().await.unwrap();
        assert_eq!(offered.fetched().len(), 1, "{of:?}");

        let restarted = (offered.world).engine(offered.world.settings(), offered.plugins.clone());
        offered.engine = restarted;
        offered.tick_minutes_after(start, 2).await;
        assert_eq!(offered.fetched().len(), 2, "{of:?}: once at once");
        for minute in 3..=11 {
            offered.tick_minutes_after(start, minute).await;
        }
        assert_eq!(offered.fetched().len(), 2, "{of:?}");
        offered.tick_minutes_after(start, 12).await;
        assert_eq!(offered.fetched().len(), 3, "{of:?}");
        let (open, ..) = offered.client_warning().await.unwrap();
        assert_eq!(open, raised, "{of:?}");
        assert_eq!(offered.client_warnings(), (1, 0), "{of:?}");
        tokio::time::resume();
    }
}

impl Offered {
    /// `download_cancel` on the Title's running Job.
    async fn cancel_download(&self) -> Result<serde_json::Value, OperationError> {
        self.cancel_download_as(Caller::User(UserId::generate()))
            .await
    }

    /// `download_cancel` on the Title's running Job, by `caller`.
    async fn cancel_download_as(
        &self,
        caller: Caller,
    ) -> Result<serde_json::Value, OperationError> {
        let title_id = self.title_id.clone();
        let job_id: String = self
            .world
            .store
            .call(move |c| {
                Ok(c.query_row(
                    "SELECT id FROM job WHERE title_id = ?1
                         AND json_extract(body, '$.state') = 'running'",
                    [&title_id],
                    |row| row.get(0),
                )?)
            })
            .await
            .unwrap();
        let mut registry = Registry::default();
        bowerbird_engine::register(&mut registry, &self.engine, &self.world.store).unwrap();
        let input = serde_json::json!({ "job_id": job_id });
        registry
            .call(CallContext { caller }, "download_cancel", input)
            .await
    }

    /// `job_list`'s newest Job of the Title.
    async fn newest_job(&self) -> serde_json::Value {
        let mut registry = Registry::default();
        bowerbird_engine::register(&mut registry, &self.engine, &self.world.store).unwrap();
        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        let input = serde_json::json!({ "title_id": self.title_id });
        let listed = registry.call(context, "job_list", input).await.unwrap();
        listed["items"][0].clone()
    }
}

/// #1879, #1899: a person's Cancel and remove ends the Job, which reads Canceled, naming who
/// canceled, after a Forget too.
/// Mutation: the cancel's refuse step names no one: null once forgotten.
#[tokio::test]
async fn a_job_canceled_and_removed_names_who_canceled() {
    for of in BOTH {
        let offered = offered(of, World::new(), None).await;
        let ada = offered.world.person("Ada").await;
        offered.tick().await;
        offered.cancel_download_as(ada).await.unwrap();
        offered.tick().await;
        offered.tick().await;
        assert_eq!(offered.added(), [offered.names[0]], "{of:?}");

        let job = offered.newest_job().await;
        assert_eq!(job["state"], "failed", "{of:?}: {job:#}");
        let by_ada = serde_json::json!({ "by": { "name": "Ada", "removed": false } });
        assert_eq!(job["canceled"], by_ada, "{of:?}: {job:#}");

        offered.forget_refusals().await;
        let job = offered.newest_job().await;
        assert_eq!(job["canceled"], by_ada, "{of:?}: forgotten");
    }
}

impl Offered {
    /// `refusal_clear` for each of the Title's Parts.
    async fn forget_refusals(&self) {
        let title_id = self.title_id.clone();
        let parts = (self.world.store)
            .call(move |c| want::parts(c, &title_id))
            .await
            .unwrap();
        let mut registry = Registry::default();
        bowerbird_engine::register(&mut registry, &self.engine, &self.world.store).unwrap();
        for part in parts {
            let context = CallContext {
                caller: Caller::User(UserId::generate()),
            };
            let input = serde_json::json!({ "part_id": part.id });
            registry
                .call(context, "refusal_clear", input)
                .await
                .unwrap();
        }
    }
}

/// BEHAVIORS.md 5.15: a canceled Download is removed with its files and its Release is
/// blocked. Nothing takes its place until the person asks: their search takes the next best,
/// and never the blocked one.
/// Mutation: `cancel_download` writes no Refusal: the search adds the first again.
#[tokio::test]
async fn a_canceled_download_is_removed_and_the_next_best_waits_for_an_ask() {
    for of in BOTH {
        let mut offered = offered(of, World::new(), None).await;
        let [first, second] = offered.names;
        let early = offered.cancel_download().await.unwrap_err();
        assert_eq!(
            early.kind,
            ErrorKind::Conflict,
            "{of:?}: nothing to cancel yet"
        );
        offered.tick().await;
        offered.cancel_download().await.unwrap();
        assert_eq!(
            offered.world.client.removed(),
            [],
            "{of:?}: the worker does it"
        );

        offered.tick().await;
        assert_eq!(offered.world.client.removed(), [id(1)], "{of:?}");
        assert_eq!(
            offered.world.client.kept_files(),
            [],
            "{of:?}: with its files"
        );
        assert_eq!(
            offered.refused(),
            [(
                first.to_owned(),
                RefusalCause::Canceled,
                "download canceled".to_owned()
            )],
            "{of:?}"
        );
        offered.tick().await;
        assert_eq!(offered.added(), [first], "{of:?}: nothing by itself");
        assert_eq!(offered.part_state().await, PartState::Missing, "{of:?}");

        let search = offered.engine.search_title(offered.title_id.clone());
        search.await.unwrap();
        offered.tick().await;
        assert_eq!(offered.added(), [first, second], "{of:?}: the next best");
        assert_eq!(offered.part_state().await, PartState::Downloading, "{of:?}");
    }
}

/// #1867: a person cancels the first and forgets its Refusal; their search takes the first
/// again and places it. The canceled Job reads the first forgotten, not refused.
/// Mutation: `job::refusals` reads every refusal as kept: the first reads refused.
#[tokio::test]
async fn a_refusal_forgotten_and_its_release_placed_reads_forgotten() {
    let offered = offered(Of::Film, World::new(), None).await;
    let [first, _] = offered.names;
    offered.tick().await;
    offered.cancel_download().await.unwrap();
    offered.tick().await;

    let mut registry = Registry::default();
    bowerbird_engine::register(&mut registry, &offered.engine, &offered.world.store).unwrap();
    let call = |operation: &'static str, input: serde_json::Value| {
        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        registry.call(context, operation, input)
    };
    let title_id = offered.title_id.clone();
    let parts = (offered.world.store)
        .call(move |c| want::parts(c, &title_id))
        .await
        .unwrap();
    let input = serde_json::json!({ "part_id": parts[0].id });
    call("refusal_clear", input).await.unwrap();
    let search = offered.engine.search_title(offered.title_id.clone());
    search.await.unwrap();
    offered.tick().await;
    assert_eq!(offered.added(), [first, first], "taken again");
    let file = DownloadFile {
        path: PathBuf::from(format!("/downloads/{first}.mkv")),
        bytes: 4 * GB,
    };
    // The client keeps one id per Release: the first's comes back.
    offered.world.client.complete(&id(1), vec![file]);
    offered.tick().await;
    offered.tick().await;

    let listed = call(
        "job_list",
        serde_json::json!({ "title_id": offered.title_id }),
    )
    .await
    .unwrap();
    let placed = &listed["items"][0];
    assert_eq!(placed["state"], "succeeded", "{listed:#}");
    assert_eq!(placed["release_name"], first, "{listed:#}");
    let canceled = &listed["items"][1]["id"];
    let got = call("job_get", serde_json::json!({ "job_id": canceled }))
        .await
        .unwrap();
    assert_eq!(got["job"]["state"], "failed", "{got:#}");
    let refusals: Vec<(String, bool)> = (got["refusals"].as_array().unwrap().iter())
        .map(|refusal| {
            let name = refusal["release_name"].as_str().unwrap().to_owned();
            (name, refusal["forgotten"].as_bool().unwrap())
        })
        .collect();
    assert_eq!(refusals, [(first.to_owned(), true)], "{got:#}");
}

/// A complete Download is removed at once too: the cancel does not wait out its Tracker's
/// rule, as a refused one does.
/// Mutation: `cancel_download` lets go of it as complete: it stays to seed.
#[tokio::test]
async fn a_canceled_complete_download_is_removed_at_once() {
    for of in BOTH {
        let mut offered = offered(of, World::new(), None).await;
        offered.tick().await;
        let file = DownloadFile {
            path: PathBuf::from(format!("/downloads/{}.mkv", offered.names[0])),
            bytes: 4 * GB,
        };
        offered.world.client.complete(&id(1), vec![file]);
        offered.cancel_download().await.unwrap();
        offered.tick().await;
        assert_eq!(offered.world.client.removed(), [id(1)], "{of:?}");
        let causes: Vec<_> = offered.refused().into_iter().map(|(_, c, _)| c).collect();
        assert_eq!(causes, [RefusalCause::Canceled], "{of:?}");
    }
}

/// A stuck Download is replaced while the client does not answer its removal. Once the
/// client answers again, the stuck Download is still removed: no Job holds it (#1681).
/// Mutation: `end_seeding` follows the Tracker's rule for an unanswered removal too.
#[tokio::test]
async fn a_stuck_download_replaced_while_the_client_is_down_is_removed_later() {
    let mut offered = replaced_while_down().await;
    offered.world.client.fail_files(None);
    answered(&offered).await;
    assert_eq!(
        offered.world.client.removed(),
        [id(1)],
        "the stuck Download no Job holds is removed"
    );
    assert_eq!(offered.replaced(), []);
    tokio::time::resume();
}

/// The hold is stored: a restart before the client answers still removes it.
/// Mutation: `left_in_client` keeps no hold.
#[tokio::test]
async fn a_download_let_go_unanswered_is_removed_after_a_restart() {
    let mut offered = replaced_while_down().await;
    offered.engine = (offered.world).engine(offered.world.settings(), offered.plugins.clone());
    offered.world.client.fail_files(None);
    answered(&offered).await;
    assert_eq!(offered.world.client.removed(), [id(1)]);
    tokio::time::resume();
}

/// A person removed it from the client by hand while it did not answer: Bowerbird asks the
/// client for no removal.
#[tokio::test]
async fn a_download_let_go_unanswered_and_removed_by_hand_asks_no_removal() {
    let offered = replaced_while_down().await;
    offered.world.client.forget(&id(1));
    offered.world.client.fail_files(None);
    answered(&offered).await;
    assert_eq!(offered.world.client.removed(), []);
    tokio::time::resume();
}

/// A film's stuck Download replaced while the client does not answer its removal; the
/// clock paused.
async fn replaced_while_down() -> Offered {
    let mut offered = offered(Of::Film, World::new(), None).await;
    tokio::time::pause();
    offered.tick().await;
    offered.status(DownloadState::Downloading, 0);
    offered.tick().await;
    tokio::time::advance(24 * HOUR).await;
    // The removal's first call does not get an answer.
    offered.world.client.fail_files(Some(OperationError::new(
        ErrorKind::Unavailable,
        "connection reset",
    )));
    offered.tick().await;
    assert_eq!(offered.replaced().len(), 1, "replaced");
    assert_eq!(offered.world.client.removed(), [], "not answered");
    offered
}

/// Five rounds an hour apart, each with one two days on, the client answering.
async fn answered(offered: &Offered) {
    for _ in 0..5 {
        tokio::time::advance(HOUR).await;
        offered.tick().await;
        offered.tick_after(2 * 86_400).await;
    }
}

impl Offered {
    /// `title_set` gives the Title `profile_id`.
    async fn set_profile(&self, profile_id: &str) {
        let mut registry = Registry::default();
        bowerbird_engine::register(&mut registry, &self.engine, &self.world.store).unwrap();
        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        let input = serde_json::json!({ "title_id": self.title_id, "profile_id": profile_id });
        registry.call(context, "title_set", input).await.unwrap();
    }

    /// Profile `id` with `levels` and `description`, the rest as saved.
    fn edited(&self, id: &str, levels: serde_json::Value, description: Option<&str>) -> Profile {
        let mut profile = self.save.borrow()[&ProfileId::new(id)].clone();
        profile.levels = serde_json::from_value(levels).unwrap();
        profile.description = description.map(str::to_owned);
        profile
    }

    /// Saves Profile `id` with `levels` and `description`, the rest as it was, after asking
    /// how many running Downloads the save rules out.
    async fn edit_profile(
        &self,
        id: &str,
        levels: serde_json::Value,
        description: Option<&str>,
    ) -> u32 {
        let edited = self.edited(id, levels, description);
        let id = ProfileId::new(id);
        let ruled_out = self.engine.ruled_out_by_edit(&id, &edited).await.unwrap();
        let mut profiles = (**self.save.borrow()).clone();
        profiles.insert(id, edited);
        self.save.send(Arc::new(profiles)).unwrap();
        ruled_out
    }

    /// Each `download_replaced` since the last call: what, by what and cause.
    fn replaced_by(&mut self) -> Vec<(String, String, RefusalCause)> {
        (self.replaced().into_iter())
            .map(|(what, by, cause, _)| (what, by, cause))
            .collect()
    }
}

/// BEHAVIORS.md 2.13: a Profile change judges a running Download again. One the new Profile
/// rules out is replaced at once by one known that fits it.
/// Mutation: `ruled_out` always `None`: the 1080p Download keeps running.
#[tokio::test]
async fn a_profile_change_ruling_out_a_running_download_replaces_it_with_one_known() {
    for of in BOTH {
        let mut offered = offered(of, World::new(), None).await;
        let [first, second] = offered.names;
        offered.tick().await;
        offered.status(DownloadState::Downloading, GB);
        offered.tick().await;
        assert_eq!(offered.added(), [first], "{of:?}");

        offered.set_profile("low").await;
        offered.tick().await;
        assert_eq!(
            offered.replaced_by(),
            [(first.to_owned(), second.to_owned(), RefusalCause::RuledOut)],
            "{of:?}"
        );
        assert_eq!(offered.world.client.removed(), [id(1)], "{of:?}");
        assert_eq!(offered.added(), [first, second], "{of:?}");
        assert_eq!(offered.part_state().await, PartState::Downloading);
        let refused = offered.refusal_list().await;
        assert_eq!(refused.len(), 1, "{of:?}");
        assert_eq!(refused[0].0, first, "{of:?}");
        assert!(
            refused[0]
                .1
                .starts_with("profile changed: meets no Level of low"),
            "{of:?}: {}",
            refused[0].1
        );
    }
}

/// A Download the new Profile still takes keeps running.
/// Mutation: `ruled_out` judging every Release out: the 1080p Download is replaced.
#[tokio::test]
async fn a_profile_change_that_still_takes_a_running_download_keeps_it() {
    let mut offered = offered(Of::Film, World::new(), None).await;
    let [first, _] = offered.names;
    offered.tick().await;
    offered.status(DownloadState::Downloading, GB);
    offered.tick().await;

    offered.set_profile("also-up").await;
    offered.tick().await;
    assert_eq!(offered.replaced(), []);
    assert_eq!(offered.world.client.removed(), []);
    assert_eq!(offered.added(), [first]);
}

/// With nothing else that fits, the ruled-out Download keeps running: the change searches
/// once at once, then the daily search looks. Once one fits, it is replaced.
/// Mutation: `search_now` always false: the change searches nothing that day.
#[tokio::test]
async fn a_ruled_out_download_with_nothing_else_stays_until_a_search_finds_one() {
    for of in BOTH {
        let only = vec![release(names(of)[0], None)];
        let mut offered = offered_with(of, World::new(), only).await;
        let [first, second] = offered.names;
        offered.tick().await;
        offered.status(DownloadState::Downloading, GB);
        offered.tick().await;
        assert_eq!(offered.feed.searches(), 1, "{of:?}");

        offered.set_profile("low").await;
        offered.tick().await;
        assert_eq!(offered.feed.searches(), 2, "{of:?}: searched at once");
        offered.tick().await;
        assert_eq!(offered.feed.searches(), 2, "{of:?}: then once a day");
        assert_eq!(offered.replaced(), [], "{of:?}");
        assert_eq!(offered.world.client.removed(), [], "{of:?}");
        assert_eq!(offered.refusal_list().await, [], "{of:?}");

        offered
            .feed
            .find(vec![release(first, None), release(second, None)]);
        offered.tick_after(25 * 3_600).await;
        assert_eq!(offered.feed.searches(), 3, "{of:?}: the next day's search");
        assert_eq!(
            offered.replaced_by(),
            [(first.to_owned(), second.to_owned(), RefusalCause::RuledOut)],
            "{of:?}"
        );
        assert_eq!(offered.added(), [first, second], "{of:?}");
    }
}

/// #1998: a restart forgets the verdict but not the Profile the Download last fit, so a
/// ruled-out Download is still ruled out.
/// Mutation: `Engine::ruled_out` keeping the Profile whatever the verdict: the ruled-out
/// Download reads as fitting after the restart and is never replaced.
#[tokio::test]
async fn a_restart_keeps_a_download_ruled_out_by_a_profile_change() {
    for of in BOTH {
        let only = vec![release(names(of)[0], None)];
        let mut offered = offered_with(of, World::new(), only).await;
        let [first, second] = offered.names;
        offered.tick().await;
        offered.status(DownloadState::Downloading, GB);
        offered.tick().await;
        offered.set_profile("low").await;
        offered.tick().await;
        assert_eq!(offered.replaced(), [], "{of:?}");

        offered.engine = (offered.world).engine(offered.world.settings(), offered.plugins.clone());
        offered
            .feed
            .find(vec![release(first, None), release(second, None)]);
        offered.tick_after(25 * 3_600).await;
        assert_eq!(
            offered.replaced_by(),
            [(first.to_owned(), second.to_owned(), RefusalCause::RuledOut)],
            "{of:?}"
        );
    }
}

/// #2777, BEHAVIORS.md 2.13: a saved edit to the Title's Profile's Levels is a Profile change.
/// The 1080p Level's maximum cut below the running Download rules it out: it is replaced by
/// one known and refused as a switch does. The save says it rules out one.
/// Mutation: `ruled_out_by_edit` counting none: the save says 0.
/// Mutation: `ruled_out` matching a kept judgment on the Profile id alone: the 1080p Download
/// keeps running.
#[tokio::test]
async fn a_profile_edit_ruling_out_a_running_download_replaces_it() {
    for of in BOTH {
        let mut offered = offered(of, World::new(), None).await;
        let [first, second] = offered.names;
        offered.tick().await;
        offered.status(DownloadState::Downloading, GB);
        offered.tick().await;
        let cut = serde_json::json!([
            { "resolution": "1080p", "max": "1GB/h" },
            { "resolution": "720p" },
        ]);
        assert_eq!(offered.edit_profile("up", cut, None).await, 1, "{of:?}");
        offered.tick().await;
        assert_eq!(
            offered.replaced_by(),
            [(first.to_owned(), second.to_owned(), RefusalCause::RuledOut)],
            "{of:?}"
        );
        assert_eq!(offered.added(), [first, second], "{of:?}");
        let refused = offered.refusal_list().await;
        assert_eq!(refused.len(), 1, "{of:?}");
        assert!(
            refused[0].1.starts_with("profile changed: "),
            "{of:?}: {}",
            refused[0].1
        );
    }
}

/// An edit to the Levels the running Download still fits, or to the description alone, keeps
/// it running, searches nothing and logs nothing; the save says it rules out none.
/// Mutation: `ruled_out` judging every Release out once its Levels changed: the 1080p
/// Download is replaced.
#[tokio::test]
async fn a_profile_edit_that_still_takes_a_running_download_keeps_it() {
    let mut offered = offered(Of::Film, World::new(), None).await;
    let [first, _] = offered.names;
    offered.tick().await;
    offered.status(DownloadState::Downloading, GB);
    offered.tick().await;
    let _ = offered.replaced();

    let widened = serde_json::json!([
        { "resolution": "1080p", "max": "50GB/h" },
        { "resolution": "720p" },
    ]);
    assert_eq!(offered.edit_profile("up", widened.clone(), None).await, 0);
    offered.tick().await;
    assert_eq!(
        offered.edit_profile("up", widened, Some("renamed")).await,
        0
    );
    offered.tick().await;
    assert_eq!(offered.feed.searches(), 1);
    assert_eq!(offered.replaced(), []);
    assert_eq!(offered.world.client.removed(), []);
    assert_eq!(offered.added(), [first]);
}

/// An edit with invalid Levels counts nothing and fails nothing, so the save refuses it at
/// the field by the item's own check.
/// Mutation: `ruled_out_by_edit` passing the compile error on: the call is an Err.
#[tokio::test]
async fn an_invalid_levels_edit_over_a_running_download_rules_out_none() {
    let offered = offered(Of::Film, World::new(), None).await;
    offered.tick().await;
    offered.status(DownloadState::Downloading, GB);
    offered.tick().await;
    let invalid = offered.edited("up", serde_json::json!([]), None);
    let ruled_out = (offered.engine)
        .ruled_out_by_edit(&ProfileId::new("up"), &invalid)
        .await;
    assert_eq!(ruled_out.ok(), Some(0));
}

/// An edit to the points changes ranking, not what the Profile takes: no running Download is
/// judged again or refused.
/// Mutation: `ruled_out` judging every Release out on each poll: the 1080p Download is
/// replaced.
#[tokio::test]
async fn a_points_edit_refuses_no_running_download() {
    let mut offered = offered(Of::Film, World::new(), None).await;
    let [first, _] = offered.names;
    offered.tick().await;
    offered.status(DownloadState::Downloading, GB);
    offered.tick().await;

    *offered.points.lock().unwrap() = Points {
        upscaled: -5_000,
        on_target: 5_000,
        ..Points::default()
    };
    offered.tick().await;
    assert_eq!(offered.feed.searches(), 1);
    assert_eq!(offered.replaced(), []);
    assert_eq!(offered.added(), [first]);
}

/// With nothing else known, the edit searches at once, as a switch does. The ruled-out verdict
/// outlasts a restart: the Levels the Download last fit are stored beside the Profile.
/// Mutation: `search_now` false for an edit: the edit searches nothing.
/// Mutation: `job::keep_judged_under` storing no Levels: after the restart the Download reads
/// as fitting and is never replaced.
#[tokio::test]
async fn a_restart_keeps_a_download_ruled_out_by_a_profile_edit() {
    let only = vec![release(names(Of::Film)[0], None)];
    let mut offered = offered_with(Of::Film, World::new(), only).await;
    let [first, second] = offered.names;
    offered.tick().await;
    offered.status(DownloadState::Downloading, GB);
    offered.tick().await;
    let cut =
        serde_json::json!([{ "resolution": "1080p", "max": "1GB/h" }, { "resolution": "720p" }]);
    assert_eq!(offered.edit_profile("up", cut.clone(), None).await, 1);
    offered.tick().await;
    assert_eq!(offered.feed.searches(), 2, "searched at once");
    let again = offered.edited("up", cut, Some("renamed"));
    let up = ProfileId::new("up");
    assert_eq!(
        offered.engine.ruled_out_by_edit(&up, &again).await.unwrap(),
        0,
        "an edit keeping the Levels rules out none"
    );
    assert_eq!(offered.replaced(), []);

    offered.engine = (offered.world).engine(offered.world.settings(), offered.plugins.clone());
    offered
        .feed
        .find(vec![release(first, None), release(second, None)]);
    offered.tick_after(25 * 3_600).await;
    assert_eq!(
        offered.replaced_by(),
        [(first.to_owned(), second.to_owned(), RefusalCause::RuledOut)]
    );
}

/// The Download put in place of a ruled-out one is judged afresh, not by the verdict on the
/// one it replaced.
/// Mutation: `Engine::replaced` keeping the Job's judgment: the 720p replacement reads as
/// ruled out under `low`, and the daily search replaces it with another 720p.
#[tokio::test]
async fn a_replacement_for_a_ruled_out_download_keeps_downloading() {
    for of in BOTH {
        let mut offered = offered(of, World::new(), None).await;
        let [first, second] = offered.names;
        offered.tick().await;
        offered.status(DownloadState::Downloading, GB);
        offered.tick().await;
        offered.set_profile("low").await;
        offered.tick().await;
        assert_eq!(offered.replaced_by().len(), 1, "{of:?}");

        offered.status_of(2, DownloadState::Downloading, GB);
        let other = second.replace("GROUP", "OTHER");
        let found = [first, second, &other].map(|name| release(name, None));
        offered.feed.find(found.to_vec());
        offered.tick_after(25 * 3_600).await;
        assert_eq!(offered.replaced_by(), [], "{of:?}");
        assert_eq!(offered.added(), [first, second], "{of:?}");
    }
}

/// A Profile kept for one Release never passes the next unjudged: back on that Profile, a
/// restart before the replacement was judged judges it, and replaces it once a search finds
/// one that fits.
/// Mutation: `job::apply` keeping `judged_under` on a new Release: the 720p replacement
/// passes under `high` unjudged and is never replaced.
#[tokio::test]
async fn a_restart_judges_a_replacement_under_the_profile_its_release_never_fit() {
    for of in BOTH {
        let mut offered = offered(of, World::new(), None).await;
        let [first, second] = offered.names;
        offered.set_profile("high").await;
        offered.tick().await;
        offered.status(DownloadState::Downloading, GB);
        offered.tick().await;
        // Unlisted, the replacement is not judged before the restart.
        offered.world.client.add_unlisted(true);
        offered.set_profile("low").await;
        offered.tick().await;
        assert_eq!(offered.replaced_by().len(), 1, "{of:?}");

        offered.set_profile("high").await;
        offered.engine = (offered.world).engine(offered.world.settings(), offered.plugins.clone());
        offered.status_of(2, DownloadState::Downloading, GB);
        let other = first.replace("GROUP", "OTHER");
        let found = [first, second, &other].map(|name| release(name, None));
        offered.feed.find(found.to_vec());
        offered.tick_after(25 * 3_600).await;
        assert_eq!(
            offered.replaced_by(),
            [(second.to_owned(), other, RefusalCause::RuledOut)],
            "{of:?}"
        );
    }
}
