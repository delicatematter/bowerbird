//! BEHAVIORS.md 5.2: a Release the client will not take, or a Download that fails, disappears or
//! arrives far smaller than promised, is refused, never chosen again, and the next best
//! tried at once, however many were refused before. So is one stuck past its time. Each case for a film and for a show's episode.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

use crate::common;

use std::collections::BTreeMap;
use std::ops::Deref;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bowerbird_core::fake::{FakeDownloadClient, FakeFeed, FakeMetadataSource, torrent_of_files};
use bowerbird_core::id::{ProfileId, TitleId, WarningId};
use bowerbird_core::plugin::{
    ClientDownloadId, ClientState, DownloadClient as _, DownloadClientKind, DownloadFigures,
    DownloadFile, DownloadState, PartMetadata, ReleaseDates, TitleMetadata, TorrentFile,
};
use bowerbird_core::{
    CallContext, Caller, ErrorKind, Event, ExternalIds, InfoHash, Kind, OperationError, Part,
    PartState, Profile, RefusalCause, Release, Scope, Scoring, TorrentHashes, WarningKind,
    confined,
};
use bowerbird_engine::Plugins;
use bowerbird_profiles::Profiles;
use bowerbird_wants::want::{self, NewWant};
use common::{GB, Rig, World, user};
use serde_json::{Value, json};
use tokio::sync::{broadcast, watch};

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
            ids: ExternalIds {
                tvdb_id: Some(900_001),
                ..ExternalIds::default()
            },
            parts: (1..=episodes)
                .map(|number| PartMetadata {
                    season: Some(1),
                    number: Some(number),
                    release_dates: ReleaseDates {
                        air: Some("2021-03-04".into()),
                        ..ReleaseDates::default()
                    },
                    ..PartMetadata::default()
                })
                .collect(),
            ..TitleMetadata::new(Kind::Show, "Ferrowind", Some(2021))
        }],
    })
}

struct Offered {
    rig: Rig,
    title_id: TitleId,
    names: [&'static str; 2],
    feed: Arc<FakeFeed>,
    events: broadcast::Receiver<bowerbird_core::LoggedEvent>,
    /// Saves the Profiles, as a Config save does.
    save: watch::Sender<Arc<BTreeMap<ProfileId, Profile>>>,
    /// `scoring` as saved now.
    scoring: Arc<Mutex<Scoring>>,
}

impl Deref for Offered {
    type Target = Rig;

    fn deref(&self) -> &Rig {
        &self.rig
    }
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
        serde_json::from_value(json!({
            "up": {
                "levels": [{ "resolution": "1080p" }, { "resolution": "720p" }],
            },
            "low": { "levels": [{ "resolution": "720p" }] },
            "high": { "levels": [{ "resolution": "1080p" }] },
            "also-up": {
                "levels": [{ "resolution": "1080p" }, { "resolution": "720p" }],
            },
        }))
        .unwrap(),
    ));
    let scoring = Arc::new(Mutex::new(Scoring::default()));
    let profiles = Profiles::new(read).with_scoring(Arc::new({
        let scoring = Arc::clone(&scoring);
        move || *scoring.lock().unwrap()
    }));
    let mut rig = Rig::with(world, json!({}), |plugins| {
        plugins.metadata_source = ferrowind(of);
        plugins.indexers = common::indexers(vec![("fake", feed.clone())]);
        plugins.profiles = profiles.clone();
    });
    rig.profiles = profiles;
    let events = rig.bus.subscribe();
    let title_id = match of {
        Of::Film => {
            let (want, _) = rig
                .matched_film("Quillon", 2019, "up", PartState::Missing, None)
                .await;
            rig.engine
                .search_title(want.title.id.clone())
                .await
                .unwrap();
            want.title.id
        }
        Of::Episode | Of::Season => {
            let bus = rig.bus.clone();
            let want = rig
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
            rig.engine
                .pace_at(bowerbird_core::date::now_seconds())
                .await;
            want.title.id
        }
    };
    Offered {
        rig,
        title_id,
        names,
        feed,
        events,
        save,
        scoring,
    }
}

fn id(n: usize) -> ClientDownloadId {
    ClientDownloadId::new(format!("fake-{n}"))
}

impl Offered {
    /// One round of the worker.
    async fn round(&self) {
        self.engine.tick().await.unwrap();
    }

    /// A round `seconds` on the wall clock from now: the daily search reads that clock.
    async fn round_after(&self, seconds: i64) {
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
        self.client.set_status(&id(n), state, 0.0, figures);
    }

    /// Every Event since the last call.
    fn logged(&mut self) -> Vec<Event> {
        let mut logged = Vec::new();
        while let Ok(event) = self.events.try_recv() {
            logged.push(event.event);
        }
        logged
    }

    /// Each `title.download_replaced` since the last call: what, by what, cause and reason.
    fn replaced(&mut self) -> Vec<(String, String, RefusalCause, String)> {
        let replaced = |event| match event {
            Event::TitleDownloadReplaced {
                release_name,
                replacement,
                cause,
                reason,
                ..
            } => Some((release_name, replacement, cause, reason)),
            _ => None,
        };
        self.logged().into_iter().filter_map(replaced).collect()
    }

    /// Each `title.download_replaced` since the last call: what, by what and cause.
    fn replaced_by(&mut self) -> Vec<(String, String, RefusalCause)> {
        (self.replaced().into_iter())
            .map(|(what, by, cause, _)| (what, by, cause))
            .collect()
    }

    /// The first Release replaced by the second for `cause`, as [`Self::replaced_by`] gives it.
    fn first_by_second(&self, cause: RefusalCause) -> [(String, String, RefusalCause); 1] {
        let [first, second] = self.names.map(str::to_owned);
        [(first, second, cause)]
    }

    /// Each `title.refused` since the last call: Release name, cause and reason.
    fn refused(&mut self) -> Vec<(String, RefusalCause, String)> {
        refused(self.logged())
    }

    /// What `title_list_refusals` serves for the Title: Release name and reason, newest first.
    async fn title_list_refusals(&self) -> Vec<(String, String)> {
        let listed = self
            .call("title_list_refusals", json!({ "title_id": self.title_id }))
            .await;
        let text = |value: &Value| value.as_str().unwrap().to_owned();
        (listed["refusals"].as_array().unwrap().iter())
            .map(|refusal| (text(&refusal["release_name"]), text(&refusal["reason"])))
            .collect()
    }

    async fn part(&self) -> Part {
        let title_id = self.title_id.clone();
        let parts = self.store.call(move |c| want::parts(c, &title_id)).await;
        parts.unwrap().remove(0)
    }

    async fn part_state(&self) -> PartState {
        self.part().await.state
    }

    async fn search(&self) {
        let search = self.engine.search_title(self.title_id.clone());
        search.await.unwrap();
    }

    /// One round, then the `stuck_downloads` check, then the rounds that carry it out.
    /// What the check answers.
    async fn check_stuck(&self) -> Option<usize> {
        self.check_stuck_after(Duration::ZERO).await
    }

    /// [`Self::check_stuck`] with the wall clock `time` on, which a restart counts by.
    async fn check_stuck_after(&self, time: Duration) -> Option<usize> {
        self.round_after(time.as_secs().try_into().unwrap()).await;
        let canceled = self.engine.give_up_stuck().await.unwrap();
        self.round().await;
        self.round().await;
        canceled
    }

    /// The first Release added, with no byte for `time` on the clock this pauses.
    async fn stuck_for(&self, time: Duration) {
        tokio::time::pause();
        self.round().await;
        self.status(DownloadState::Downloading, 0);
        self.round().await;
        tokio::time::advance(time).await;
        self.round().await;
    }

    /// A Feed, read before, brings `name`.
    async fn feed_brings(&self, name: &str) {
        let start = common::now();
        self.engine.follow(start).await;
        self.feed.publish([release(name, None)]);
        self.engine.follow(start + 60).await;
        self.round().await;
        self.round().await;
    }

    /// The Title's flags, as `title_read` serves them.
    async fn flags(&self) -> Value {
        let input = json!({ "title_id": self.title_id });
        self.call("title_read", input).await["flags"].clone()
    }

    /// Both Releases of [`names`] now found.
    fn find_both(&self) {
        let both = self.names.map(|name| release(name, None));
        self.feed.find(both.to_vec());
    }

    /// The first Release was refused for `cause` with `reason`, served as such, and the
    /// second is downloading in its place. The second then vanishes too, and a fresh search
    /// adds neither again.
    async fn assert_next_tried(&mut self, case: &str, cause: RefusalCause, reason: &str) {
        let [first, second] = self.names;
        assert_eq!(
            self.refused(),
            [(first.to_owned(), cause, reason.to_owned())],
            "{case}: release_refused"
        );
        assert_eq!(
            self.title_list_refusals().await,
            [(first.to_owned(), reason.to_owned())],
            "{case}: title_list_refusals"
        );
        assert_eq!(
            self.taken(),
            [first, second],
            "{case}: the next tried at once"
        );
        let state = self.part_state().await;
        assert_eq!(state, PartState::Downloading, "{case}: the next");

        self.client.forget(&id(self.taken().len()));
        self.round().await;
        let refused: Vec<_> = self.refused().into_iter().map(|(name, ..)| name).collect();
        assert_eq!(refused, [second], "{case}: the next failed too");
        self.search().await;
        self.round().await;
        assert_eq!(self.taken(), [first, second], "{case}: neither added again");
    }
}

/// Each `title.refused`: Release name, cause and reason.
fn refused(events: Vec<Event>) -> Vec<(String, RefusalCause, String)> {
    let refused = |event| match event {
        Event::TitleRefused {
            release_name,
            cause,
            reason,
            ..
        } => Some((release_name, cause, reason)),
        _ => None,
    };
    events.into_iter().filter_map(refused).collect()
}

const BOTH: [Of; 2] = [Of::Film, Of::Episode];
const HOUR: Duration = Duration::from_secs(3_600);
/// `downloads.stuck_after` by default.
const LIMIT: Duration = Duration::from_secs(7 * 24 * 3_600);
const VANISHED: &str = "the download is gone from the client";

/// How the first Release fails.
#[derive(Debug, Clone, Copy)]
enum Fault {
    NotAdded,
    Vanished,
    /// qBittorrent answers an add before it lists the torrent: a Download not listed yet has
    /// not vanished until a minute has passed.
    NeverListed,
    /// Listed after half a minute, then gone.
    ListedLateThenGone,
    FarSmaller,
}

#[tokio::test]
async fn a_release_not_added_vanished_or_far_too_small_is_refused_and_the_next_tried() {
    for of in BOTH {
        for fault in [
            Fault::NotAdded,
            Fault::Vanished,
            Fault::NeverListed,
            Fault::ListedLateThenGone,
            Fault::FarSmaller,
        ] {
            let case = format!("{of:?}, {fault:?}");
            let mut offered = offered(of, World::new(), None).await;
            let client = offered.client.clone();
            let (cause, reason) = match fault {
                Fault::NotAdded => {
                    let reason = "qBittorrent cannot read the torrent file";
                    let error = OperationError::new(ErrorKind::InvalidInput, reason);
                    client.fail_adds_of(offered.names[0], error);
                    offered.round().await;
                    (RefusalCause::NotAdded, reason)
                }
                Fault::Vanished => {
                    offered.round().await;
                    client.forget(&id(1));
                    offered.round().await;
                    (RefusalCause::Vanished, VANISHED)
                }
                Fault::NeverListed => {
                    tokio::time::pause();
                    client.add_unlisted(true);
                    offered.round().await;
                    tokio::time::advance(Duration::from_secs(59)).await;
                    offered.round().await;
                    assert_eq!(offered.refused(), [], "{case}: 59 s unlisted");

                    client.add_unlisted(false);
                    tokio::time::advance(Duration::from_secs(1)).await;
                    offered.round().await;
                    (RefusalCause::Vanished, VANISHED)
                }
                Fault::ListedLateThenGone => {
                    tokio::time::pause();
                    client.add_unlisted(true);
                    offered.round().await;
                    tokio::time::advance(Duration::from_secs(30)).await;
                    offered.round().await;
                    assert_eq!(offered.refused(), [], "{case}: 30 s unlisted");
                    assert_eq!(offered.taken(), [offered.names[0]], "{case}: 30 s unlisted");

                    let none = DownloadFigures::default();
                    client.set_status(&id(1), DownloadState::Downloading, 0.1, none);
                    tokio::time::advance(Duration::from_secs(60)).await;
                    offered.round().await;
                    assert_eq!(offered.refused(), [], "{case}: listed, so downloading");
                    let state = offered.part_state().await;
                    assert_eq!(state, PartState::Downloading, "{case}: listed");

                    client.forget(&id(1));
                    client.add_unlisted(false);
                    offered.round().await;
                    (RefusalCause::Vanished, VANISHED)
                }
                Fault::FarSmaller => {
                    offered.round().await;
                    // Under a quarter of the 4 GB promised.
                    offered.complete(1, 900_000_000);
                    offered.round().await;
                    (RefusalCause::Short, "900MB of 4GB")
                }
            };
            // Never added, gone, or complete with its Tracker Unmanaged, so left to seed.
            assert_eq!(client.removed(), [], "{case}");
            offered.assert_next_tried(&case, cause, reason).await;
            if matches!(fault, Fault::NeverListed | Fault::ListedLateThenGone) {
                tokio::time::resume();
            }
        }
    }
}

/// How a Download stands in the client left for another.
#[derive(Debug, Clone, Copy, PartialEq)]
enum LeftAs {
    InProgress,
    NotBegun,
    /// Another torrent there uses its files, or the client does not say.
    Shared,
    MaybeShared,
    Finished,
    /// In error at 100%, as Deluge says it.
    InError,
    /// Finished, and on its way into the Library.
    Placing,
    /// Its files are checked again, perhaps of a finished one.
    Checking,
    /// A person gave it another category there.
    NotOurs,
    /// Its file is in a Media path.
    InLibrary,
    ClientDown,
    GoneThere,
}

/// Another client chosen, or its address changed: the client left keeps every Download but
/// Bowerbird's own in progress. In each case nothing is refused and the new client gets the same
/// Release. A picked one stays picked.
#[tokio::test]
async fn a_download_in_progress_is_removed_from_the_client_left_and_queued_again_in_the_new_one() {
    // What is removed there, whether its files are kept, and what the save says first:
    // removed, staying and finished.
    let cases = [
        (LeftAs::InProgress, true, false, (1, 0, 0)),
        (LeftAs::NotBegun, true, true, (1, 0, 0)),
        (LeftAs::Shared, true, true, (1, 0, 0)),
        (LeftAs::MaybeShared, true, true, (1, 0, 0)),
        (LeftAs::Finished, false, false, (0, 0, 1)),
        (LeftAs::InError, true, false, (1, 0, 0)),
        (LeftAs::Placing, false, false, (0, 0, 1)),
        (LeftAs::Checking, false, false, (0, 1, 0)),
        (LeftAs::NotOurs, false, false, (0, 1, 0)),
        (LeftAs::InLibrary, false, false, (0, 1, 0)),
        (LeftAs::ClientDown, false, false, (0, 1, 0)),
        (LeftAs::GoneThere, false, false, (0, 0, 0)),
    ];
    let ways = [Some(DownloadClientKind::Transmission), None];
    for (of, kind) in BOTH.into_iter().flat_map(|of| ways.map(|kind| (of, kind))) {
        for (left_as, removed, kept, says) in cases {
            let picked = kind.is_some();
            let case = format!("{of:?}, {kind:?}, {left_as:?}");
            let mut offered = offered(of, World::new(), None).await;
            offered.round().await;
            let first = offered.names[0];
            if picked {
                let sql = "UPDATE job SET body = json_set(body, '$.picked', json('true'))";
                let set = offered.store.call(|c| Ok(c.execute(sql, [])?));
                set.await.unwrap();
            }
            let partial = match left_as {
                LeftAs::InLibrary => offered.world.path("films/part.mkv"),
                _ => offered.world.path("part.mkv"),
            };
            if left_as != LeftAs::NotBegun {
                std::fs::write(&partial, b"part").unwrap();
            }
            let old = offered.client.clone();
            let begun = if left_as == LeftAs::NotBegun { 0 } else { GB };
            offered.status(DownloadState::Downloading, begun);
            let file = DownloadFile {
                path: partial,
                bytes: 4 * GB,
            };
            old.set_files(&id(1), vec![file]);
            match left_as {
                LeftAs::InProgress | LeftAs::NotBegun | LeftAs::InLibrary => {}
                LeftAs::Shared => old.set_shares_files(Ok(true)),
                LeftAs::MaybeShared => {
                    let failed = OperationError::new(ErrorKind::Internal, "no answer");
                    old.set_shares_files(Err(failed));
                }
                LeftAs::Finished => offered.complete(1, 4 * GB),
                LeftAs::InError => {
                    let none = DownloadFigures::default();
                    old.set_status(&id(1), DownloadState::Error, 1.0, none);
                }
                LeftAs::Placing => {
                    let sql = "UPDATE job SET body = json_set(body, '$.stage', 'process')";
                    let set = offered.store.call(|c| Ok(c.execute(sql, [])?));
                    set.await.unwrap();
                }
                LeftAs::Checking => old.check(&id(1), 0.4),
                LeftAs::NotOurs => old.take_label(&id(1)),
                LeftAs::ClientDown => {
                    let down = OperationError::new(ErrorKind::Unavailable, "connection refused");
                    old.set_down(Some(down));
                }
                LeftAs::GoneThere => old.forget(&id(1)),
            }

            let new = Arc::new(FakeDownloadClient::default());
            match kind {
                Some(kind) => new.become_kind(kind),
                None => new.move_to("http://other"),
            }
            let former = offered.world.plugins().former_client;
            let engine = offered.engine.clone();
            let left = async || {
                let address = new.address();
                let left = engine.left_behind(new.kind(), &address, former.as_ref());
                let left = left.await.unwrap();
                assert!(left.len() <= 1, "{case}: {left:?}");
                (left.first()).map_or((0, 0, 0), |left| (left.removed, left.stays, left.finished))
            };
            assert_eq!(left().await, says, "{case}: said");
            assert_eq!(old.removed(), [], "{case}: said only");
            *offered.world.switched_to.lock().unwrap() = Some(new.clone());
            for _ in 0..3 {
                offered.round().await;
            }
            let ids = |is: bool| if is { vec![id(1)] } else { vec![] };
            assert_eq!(old.removed(), ids(removed), "{case}");
            assert_eq!(old.kept_files(), ids(kept), "{case}");
            assert_eq!(offered.refused(), [], "{case}");
            assert_eq!(offered.taken(), [first], "{case}: once in the old client");
            let added: Vec<_> = new.added().into_iter().map(|added| added.name).collect();
            assert_eq!(added, [first], "{case}");
            assert_eq!(new.removed(), [], "{case}");
            assert_eq!(offered.client_warning().await, None, "{case}");
            assert_eq!(left().await, (0, 0, 0), "{case}");
            let state = offered.part_state().await;
            assert_eq!(state, PartState::Downloading, "{case}");
            let mark: Option<bool> = offered
                .store
                .call(|c| {
                    let sql = "SELECT json_extract(body, '$.picked') FROM job";
                    Ok(c.query_row(sql, [], |row| row.get(0))?)
                })
                .await
                .unwrap();
            assert_eq!(mark.unwrap_or_default(), picked, "{case}");

            // Gone from the client it is in now: refused as before.
            new.forget(&id(1));
            offered.round().await;
            let vanished = (RefusalCause::Vanished, VANISHED.to_owned());
            let refused = [(first.to_owned(), vanished.0, vanished.1)];
            assert_eq!(offered.refused(), refused, "{case}");
        }
    }
}

/// A client answers a removal and deletes the files after. A file on its way out is not left for
/// the new client to start on, whether it has its own name or an unfinished one's.
#[tokio::test]
async fn the_new_client_gets_the_release_once_the_old_ones_files_are_deleted() {
    for unfinished in ["", ".part", ".!qB"] {
        let offered = offered(Of::Film, World::new(), None).await;
        offered.round().await;
        offered.status(DownloadState::Downloading, GB);
        let path = offered.world.path("part.mkv");
        let there = offered.world.path(format!("part.mkv{unfinished}"));
        std::fs::write(&there, b"part").unwrap();
        let old = offered.client.clone();
        old.set_files(
            &id(1),
            vec![DownloadFile {
                path,
                bytes: 4 * GB,
            }],
        );
        let new = Arc::new(FakeDownloadClient::default());
        new.become_kind(DownloadClientKind::Transmission);
        *offered.world.switched_to.lock().unwrap() = Some(new.clone());

        tokio::time::pause();
        let deletes = async {
            let mut tick = tokio::time::interval(Duration::from_millis(1));
            while old.removed().is_empty() {
                tick.tick().await;
            }
            tokio::time::advance(Duration::from_secs(1)).await;
            let added = new.added().len();
            confined::remove_file(offered.world.dir.path(), &there).unwrap();
            added
        };
        let (added, _) = tokio::join!(deletes, async {
            offered.round().await;
            offered.round().await;
        });
        assert_eq!(added, 0, "{unfinished:?}: not before");
        assert_eq!(new.added().len(), 1, "{unfinished:?}");
        tokio::time::resume();
    }
}

/// The files are gone here at once, and the new client can still see them for a moment.
#[tokio::test]
async fn the_new_client_gets_the_release_a_moment_after_the_files_are_gone() {
    let offered = offered(Of::Film, World::new(), None).await;
    offered.round().await;
    offered.status(DownloadState::Downloading, GB);
    let new = Arc::new(FakeDownloadClient::default());
    new.become_kind(DownloadClientKind::Transmission);
    *offered.world.switched_to.lock().unwrap() = Some(new.clone());

    let switched = std::time::Instant::now();
    offered.round().await;
    offered.round().await;
    assert_eq!(new.added().len(), 1);
    assert!(switched.elapsed() >= Duration::from_millis(250));
}

/// The same client gets another address while two Jobs share one Download: the first removes it and
/// queues it again there, and the second does not remove that one.
#[tokio::test]
async fn a_shared_download_is_removed_once_when_its_client_gets_another_address() {
    let mut offered = offered(Of::Season, World::new(), None).await;
    offered.round().await;
    offered.status(DownloadState::Downloading, GB);
    // The second episode's Job is another one, with the same season pack.
    let copy = "INSERT INTO job SELECT 'job_00000000000000002', title_id,
        json_set(body, '$.id', 'job_00000000000000002') FROM job";
    let give = "UPDATE job_part SET job_id = 'job_00000000000000002'
        WHERE part_id = (SELECT id FROM part WHERE json_extract(body, '$.number') = 2)";
    let copied = (offered.store).call(|c| Ok(c.execute(copy, [])? + c.execute(give, [])?));
    assert_eq!(copied.await.unwrap(), 2);

    offered.client.move_to("http://other");
    offered.round().await;
    offered.round().await;
    assert_eq!(offered.client.removed(), [id(1)]);
    assert_eq!(offered.refused(), []);
    let states = offered.client.downloads(&[id(1)]).await.unwrap();
    assert_eq!(states.len(), 1, "there again");
}

/// A Download the client still has though no Job holds it, such as one that finished there
/// before another client was chosen, is not taken as the Release's: its files can be another
/// client's by now. It is added anew, its files kept for the client to check. One of another
/// program is not touched.
#[tokio::test]
async fn a_download_no_job_holds_is_added_anew_not_taken_as_finished() {
    for of in BOTH {
        for ours in [true, false] {
            let case = format!("{of:?}, ours: {ours}");
            let offered = offered(of, World::new(), None).await;
            offered.round().await;
            let old = offered.client.clone();
            offered.complete(1, 4 * GB);
            if !ours {
                old.take_label(&id(1));
            }
            let new = Arc::new(FakeDownloadClient::default());
            new.become_kind(DownloadClientKind::Deluge);
            let chosen = offered.world.switched_to.clone();
            *chosen.lock().unwrap() = Some(new.clone());
            for _ in 0..3 {
                offered.round().await;
            }
            assert_eq!(old.removed(), [], "{case}: finished, so left");

            // Back while it is in progress in the other one.
            *chosen.lock().unwrap() = None;
            offered.round().await;
            let kept = if ours { vec![id(1)] } else { vec![] };
            assert_eq!(old.kept_files(), kept, "{case}");
            assert_eq!(old.removed(), kept, "{case}");
            if ours {
                let state = offered.part_state().await;
                assert_eq!(
                    state,
                    PartState::Downloading,
                    "{case}: not taken as finished"
                );
                let now = old.downloads(&[id(1)]).await.unwrap();
                assert_eq!(now[0].state, DownloadState::Queued, "{case}: to be checked");
            }
        }
    }
}

/// BEHAVIORS.md 7.4: a client that does not answer is shown as a problem, and the chosen Release
/// waits for it, refused for nothing and with no other taken, until it answers. A Job
/// that chose while the client was known to be down fetches the torrent file only once it
/// answers.
#[tokio::test]
async fn a_release_waits_out_a_client_that_does_not_answer() {
    for of in BOTH {
        for known in [false, true] {
            let case = format!("{of:?}, known down: {known}");
            let world = World::new();
            let down = OperationError::new(ErrorKind::Unavailable, "connection refused");
            world.client.fail_adds(Some(down.clone()));
            world.client.fail_lists(Some(down));
            if known {
                let earlier = world.engine(world.settings(), world.plugins());
                earlier.tick().await.unwrap();
            }
            let mut offered = offered(of, world, None).await;
            for _ in 0..3 {
                offered.round().await;
            }
            let first = offered.names[0];
            let tries = offered.taken();
            if known {
                assert_eq!(tries, Vec::<String>::new(), "{case}: down, not asked");
                assert_eq!(offered.fetched(), Vec::<String>::new(), "{case}: down");
            } else {
                assert!(!tries.is_empty(), "{case}: down, the add was tried");
                assert!(tries.iter().all(|name| name == first), "{case}: {tries:?}");
            }
            let (_, _, reason) = offered.client_warning().await.unwrap();
            assert_eq!(reason, "connection refused", "{case}: down");
            let state = offered.part_state().await;
            assert_ne!(state, PartState::Downloading, "{case}: down");

            offered.client.fail_adds(None);
            offered.client.fail_lists(None);
            offered.round().await;
            offered.round().await;
            let mut once = tries;
            once.push(first.to_owned());
            assert_eq!(offered.taken(), once, "{case}: added once it answers");
            if known {
                assert_eq!(offered.fetched(), [first], "{case}: fetched once, then");
            }
            let state = offered.part_state().await;
            assert_eq!(state, PartState::Downloading, "{case}: answered");
            assert_eq!(offered.client_warning().await, None, "{case}: answered");
            assert_eq!(offered.refused(), [], "{case}: answered");
            assert_eq!(offered.title_list_refusals().await, [], "{case}: answered");
        }
    }
}

/// BEHAVIORS.md 5.2: a Download with no byte or stopped part way for 7 days is canceled and
/// Blocked at the next check, and the next Release tried. Time queued or paused in the client
/// does not count; a restart keeps how long it has been stuck.
#[tokio::test]
async fn a_stuck_download_is_canceled_at_its_limit_and_the_next_tried() {
    let part_way = [GB, 16 * GB / 10];
    for of in BOTH {
        for (cause, restart, got, reason) in [
            (
                RefusalCause::NotStarted,
                false,
                &[0][..],
                "did not start in 7 days",
            ),
            (
                RefusalCause::NotStarted,
                true,
                &[0][..],
                "did not start in 7 days",
            ),
            (
                RefusalCause::Stalled,
                false,
                &part_way[..],
                "stalled for 7 days",
            ),
        ] {
            let case = format!("{of:?}, {cause:?}, restart: {restart}");
            let mut offered = offered(of, World::new(), None).await;
            let [first, second] = offered.names;
            tokio::time::pause();
            offered.round().await;
            // Polled through two days paused and two queued.
            for state in [DownloadState::Paused, DownloadState::Queued] {
                offered.status(state, got[0]);
                offered.round().await;
                tokio::time::advance(48 * HOUR).await;
                offered.round().await;
            }
            for bytes in got {
                offered.status(DownloadState::Downloading, *bytes);
                offered.round().await;
            }
            tokio::time::advance(LIMIT - HOUR).await;
            assert_eq!(
                offered.check_stuck().await,
                Some(0),
                "{case}: an hour short"
            );
            assert_eq!(offered.refused(), [], "{case}: an hour short");
            assert_eq!(offered.taken(), [first], "{case}: an hour short");

            if restart {
                offered.rig.restart();
            }
            tokio::time::advance(HOUR).await;
            let canceled = offered.check_stuck_after(LIMIT).await;
            assert_eq!(canceled, Some(1), "{case}: at its limit");
            let refused = [(first.to_owned(), cause, reason.to_owned())];
            assert_eq!(offered.refused(), refused, "{case}: at its limit");
            assert_eq!(offered.client.removed(), [id(1)], "{case}: at its limit");
            assert_eq!(offered.taken(), [first, second], "{case}: at its limit");
            let listed = json!({ "title_id": offered.title_id });
            let listed = offered.call("title_list_refusals", listed).await;
            assert_eq!(listed["refusals"][0]["blocked_by"], "bowerbird", "{case}");
            let state = offered.part_state().await;
            assert_eq!(state, PartState::Downloading, "{case}: the next");
            tokio::time::resume();
        }
    }
}

/// With nothing else anywhere the stuck Download goes all the same: the film or episode reads
/// Missing after the one search, and waits for a Feed.
#[tokio::test]
async fn a_stuck_download_with_nothing_else_is_canceled_and_searched_for_once() {
    for of in BOTH {
        let only = vec![release(names(of)[0], None)];
        let offered = offered_with(of, World::new(), only).await;
        let [first, second] = offered.names;
        offered.stuck_for(LIMIT).await;
        assert_eq!(offered.feed.searches(), 1, "{of:?}: until its check");
        assert_eq!(offered.check_stuck().await, Some(1), "{of:?}");
        assert_eq!(offered.client.removed(), [id(1)], "{of:?}");
        assert_eq!(offered.part_state().await, PartState::Missing, "{of:?}");
        assert_eq!(offered.feed.searches(), 2, "{of:?}: at once");

        offered.find_both();
        for day in 1..=3 {
            offered.round_after(day * 25 * 3_600).await;
        }
        assert_eq!(offered.feed.searches(), 2, "{of:?}: no daily retry");
        offered.feed_brings(second).await;
        assert_eq!(offered.taken(), [first, second], "{of:?}: from a feed");
        tokio::time::resume();
    }
}

/// While the client does not answer, the check is skipped: nothing is known of its Downloads.
/// Back, one that gained again is kept however long it was away.
#[tokio::test]
async fn a_client_that_does_not_answer_skips_the_check() {
    let mut offered = offered(Of::Film, World::new(), None).await;
    offered.stuck_for(LIMIT - HOUR).await;
    let down = OperationError::new(ErrorKind::Unavailable, "connection refused");
    offered.client.set_down(Some(down));
    tokio::time::advance(2 * LIMIT).await;
    assert_eq!(offered.check_stuck().await, None);

    offered.client.set_down(None);
    offered.round().await;
    tokio::time::advance(HOUR).await;
    offered.status(DownloadState::Downloading, GB);
    offered.round().await;
    assert_eq!(offered.check_stuck().await, Some(0), "back and downloading");
    assert_eq!(offered.refused(), []);
    assert_eq!(offered.client.removed(), []);
    tokio::time::resume();
}

/// A Release given up on is not taken when a Feed brings it again; a fresh one from the
/// same Feed is.
#[tokio::test]
async fn a_release_given_up_on_is_not_taken_from_a_feed() {
    for of in BOTH {
        let mut offered = offered(of, World::new(), None).await;
        let [first, second] = offered.names;
        offered.round().await;
        offered.client.forget(&id(1));
        offered.round().await;
        offered.client.forget(&id(2));
        offered.round().await;
        let refused = offered.refused().into_iter();
        let refused: Vec<_> = refused.map(|(name, ..)| name).collect();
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
        assert_eq!(offered.taken(), [first, second], "{of:?}: neither again");
        let fresh = first.replace("-GROUP", "-OTHER");
        poll(start + 120, vec![release(&fresh, None)]).await;
        assert_eq!(offered.taken(), [first, second, &fresh], "{of:?}");
    }
}

impl Offered {
    /// `title_read`'s word for the Want, whose one Part counts under that word alone, and the
    /// Download's `stuck` kind and state as `download_list` serves them.
    async fn reads(&self, of: Of, word: &str, stuck: Option<&str>, listed_state: &str) {
        let title_id = self.title_id.clone();
        let want = self.store.call(move |c| want::of_title(c, &title_id)).await;
        let input = json!({ "want_id": want.unwrap().unwrap().id });
        let got = self.call("title_read", input).await;
        assert_eq!(got["want"]["state"], word, "{of:?}");
        for counted in ["downloading", "not_started", "stalled", "paused", "error"] {
            assert_eq!(
                got["want"]["progress"][counted],
                u64::from(counted == word),
                "{of:?} {word}: {counted}"
            );
        }
        let listed = self.call("download_list", json!({})).await;
        let download = &listed["items"][0];
        let kind = download["stuck"]["kind"].as_str();
        assert_eq!(kind, stuck, "{of:?} {word}");
        assert_eq!(download["state"], listed_state, "{of:?} {word}");
    }
}

/// A Download with no byte for over an hour reads `not_started`, and `stalled` once it
/// got some bytes and stopped again: on its Want, whose Parts count under that word and never
/// as downloading, and in `download_list`'s `stuck`. One paused or in error in the
/// client reads that word.
#[tokio::test]
async fn a_downloads_want_and_parts_read_its_word_as_download_list_serves_it() {
    for of in BOTH {
        let offered = offered(of, World::new(), None).await;
        tokio::time::pause();
        offered.round().await;
        offered.status(DownloadState::Downloading, 0);
        offered.round().await;
        (offered.reads(of, "downloading", None, "downloading")).await;
        tokio::time::advance(HOUR + HOUR / 2).await;
        offered.round().await;
        (offered.reads(of, "not_started", Some("not_started"), "downloading")).await;

        offered.status(DownloadState::Downloading, GB);
        offered.round().await;
        (offered.reads(of, "downloading", None, "downloading")).await;
        tokio::time::advance(2 * HOUR).await;
        offered.round().await;
        (offered.reads(of, "stalled", Some("stalled"), "downloading")).await;

        offered.status(DownloadState::Paused, GB);
        offered.round().await;
        offered.reads(of, "paused", None, "paused").await;
        offered.status(DownloadState::Error, GB);
        offered.round().await;
        offered.reads(of, "error", None, "error").await;
        offered.status(DownloadState::Downloading, 2 * GB);
        offered.round().await;
        (offered.reads(of, "downloading", None, "downloading")).await;
        tokio::time::resume();
    }
}

/// `title.download_stalled` fires once, when a Download stalls, with no byte or part way, not while
/// it is still downloading, and not again after a restart. The Download stays.
#[tokio::test]
async fn a_stall_fires_its_automations_once() {
    for bytes in [0, GB] {
        stalls_once(bytes).await;
    }
}

async fn stalls_once(bytes: u64) {
    let mut offered = offered(BOTH[0], World::new(), None).await;
    let item = json!({
        "name": "Stalls", "triggers": ["title.download_stalled"],
        "code": "fn run(event) { [webhook_send()] }",
        "webhook": {"url": "https://one.example/"},
    });
    let one: bowerbird_automations::Automation = serde_json::from_value(item).unwrap();
    let id = bowerbird_core::id::AutomationId::new("one");
    (offered.store)
        .call(move |c| bowerbird_wants::testing::save_automation(c, &id, &one))
        .await
        .unwrap();
    let store = offered.store.clone();
    let webhooks = async || -> u32 {
        (store)
            .call(|c| Ok(c.query_row("SELECT count(*) FROM webhook", [], |row| row.get(0))?))
            .await
            .unwrap()
    };
    tokio::time::pause();
    offered.round().await;
    offered.status(DownloadState::Downloading, bytes);
    offered.round().await;
    assert_eq!(webhooks().await, 0, "downloading");
    tokio::time::advance(2 * HOUR).await;
    for _ in 0..3 {
        offered.round().await;
    }
    assert_eq!(webhooks().await, 1, "{bytes}: stalled");
    offered.rig.restart();
    for _ in 0..3 {
        offered.round_after(2 * 60 * 60).await;
    }
    tokio::time::resume();
    assert_eq!(webhooks().await, 1, "{bytes}: after a restart");
    assert_eq!(offered.client.removed().len(), 0, "{bytes}: it stays");
}

/// A Download the client stopped on its own error opens the client's Warning, yet holds back no
/// other Job, and only its own Want reads Error: the client answers, so another Want
/// downloading reads Downloading, not Client down.
#[tokio::test]
async fn one_download_in_error_leaves_every_other_job_and_want_alone() {
    let other = "Brasswick.2020.1080p.WEB-DL-GROUP";
    let mut found: Vec<Release> = names(Of::Film).iter().map(|n| release(n, None)).collect();
    found.push(release(other, None));
    let offered = offered_with(Of::Film, World::new(), found).await;
    offered.round().await;
    offered.status(DownloadState::Error, GB);
    offered.round().await;
    let (_, state, _) = offered.client_warning().await.unwrap();
    assert_eq!(state, Some(ClientState::Error), "stopped");

    let (want, _) = offered
        .matched_film("Brasswick", 2020, "up", PartState::Missing, None)
        .await;
    offered.engine.search_title(want.title.id).await.unwrap();
    offered.round().await;
    assert_eq!(offered.fetched(), [offered.names[0], other], "the other");
    assert_eq!(offered.taken(), [offered.names[0], other], "the other");

    offered.status_of(2, DownloadState::Downloading, GB);
    offered.round().await;
    let (_, state, _) = offered.client_warning().await.unwrap();
    assert_eq!(state, Some(ClientState::Error), "both in the client");
    let listed = offered.call("title_list_wanted", json!({})).await;
    let text = |value: &Value| value.as_str().unwrap().to_owned();
    let mut states: Vec<_> = (listed["items"].as_array().unwrap().iter())
        .map(|item| (text(&item["title"]["name"]), text(&item["state"])))
        .collect();
    states.sort();
    assert_eq!(
        states,
        [
            ("Brasswick".to_owned(), "downloading".to_owned()),
            ("Quillon".to_owned(), "error".to_owned()),
        ],
        "both in the client"
    );
}

/// The client's why of a Stuck Download, such as its Tracker's error, is served with
/// its `stuck`. The client is asked once a poll, only while it is shown Stuck; a page read
/// asks nothing.
#[tokio::test]
async fn a_stuck_download_serves_the_clients_why_asked_once_a_poll() {
    let offered = offered(Of::Film, World::new(), None).await;
    let client = &offered.client;
    let listed = async || {
        let got = offered.call("download_list", json!({})).await;
        got["items"][0]["stuck"]["reason"]
            .as_str()
            .map(str::to_owned)
    };
    client.set_stuck_reason(&id(1), "Tracker: Host is unreachable");
    tokio::time::pause();
    offered.round().await;
    offered.status(DownloadState::Downloading, 0);
    offered.round().await;
    offered.round().await;
    assert_eq!(client.why_stuck_asked(), [], "not stuck yet");

    tokio::time::advance(HOUR + HOUR / 2).await;
    offered.round().await;
    assert_eq!(
        listed().await,
        None,
        "shown stuck this poll: asked at the next"
    );
    offered.round().await;
    offered.round().await;
    assert_eq!(client.why_stuck_asked(), [id(1), id(1)], "once a poll");
    let why = Some("Tracker: Host is unreachable".to_owned());
    assert_eq!(listed().await, why);
    assert_eq!(
        client.why_stuck_asked().len(),
        2,
        "a page read asks nothing"
    );

    client.set_down(Some(OperationError::new(ErrorKind::Unavailable, "down")));
    offered.round().await;
    client.set_down(None);
    assert_eq!(listed().await, why, "kept while the client does not answer");

    offered.status(DownloadState::Downloading, GB);
    offered.round().await;
    offered.round().await;
    assert_eq!(listed().await, None, "bytes came");
    let asked = client.why_stuck_asked().len();
    offered.round().await;
    assert_eq!(client.why_stuck_asked().len(), asked, "no longer asked");
    tokio::time::resume();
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
            offered.client.fail_adds_of(
                name,
                OperationError::new(ErrorKind::InvalidInput, "qBittorrent refused it"),
            );
        }
        for _ in 0..11 {
            offered.round().await;
        }
        let added = offered.taken();
        assert_eq!(added.len(), 11, "{of:?}: each tried once: {added:?}");
        assert_eq!(added.last(), all.last(), "{of:?}");
        assert_eq!(offered.title_list_refusals().await.len(), 10, "{of:?}");
        assert_eq!(offered.part_state().await, PartState::Downloading, "{of:?}");
    }
}

/// A v1 torrent file with one made-up file in it.
fn torrent_file() -> TorrentFile {
    let mut file = b"d4:infod6:lengthi12e4:name5:a.mkv12:piece lengthi16384e6:pieces20:".to_vec();
    file.extend_from_slice(&[7; 20]);
    file.extend_from_slice(b"ee");
    TorrentFile(file)
}

/// A torrent file is added only when it is the torrent that was listed; another is never sent,
/// its Release refused and the next tried.
#[tokio::test]
async fn a_torrent_file_is_added_only_when_it_is_the_one_listed() {
    let file = torrent_file();
    let same = TorrentHashes::of(&file.0).unwrap().best().clone();
    let other: InfoHash = "000102030405060708090a0b0c0d0e0f10111213".parse().unwrap();
    for of in BOTH {
        for listed in [&same, &other] {
            let case = format!("{of:?}, the listed one: {}", listed == &same);
            let mut offered = offered(of, World::new(), Some(listed)).await;
            let [first, second] = offered.names;
            let torrent = (first.to_owned(), file.clone());
            offered.feed.torrents.lock().unwrap().extend([torrent]);
            offered.round().await;
            let refused = offered.refused();
            if listed == &same {
                assert_eq!(refused, [], "{case}");
                assert_eq!(offered.taken(), [first], "{case}");
                continue;
            }
            let reason = "the file is not the torrent that was listed".to_owned();
            assert_eq!(
                refused,
                [(first.to_owned(), RefusalCause::WrongTorrent, reason)],
                "{case}: one release_refused"
            );
            assert_eq!(
                offered.taken(),
                [second],
                "{case}: never sent, the next tried"
            );
            let state = offered.part_state().await;
            assert_eq!(state, PartState::Downloading, "{case}");
        }
    }
}

/// A torrent whose file list holds a program, or neither a video nor an archive, is never sent,
/// and the next Release is tried. What comes beside a video refuses nothing.
#[tokio::test]
async fn a_torrent_with_a_program_or_no_video_is_never_added() {
    let of_files = |files: &[&str]| {
        let files: Vec<(&str, &[u8])> = files.iter().map(|name| (*name, &b"a"[..])).collect();
        torrent_of_files("Brasswick", &files, 16_384)
    };
    for of in BOTH {
        for (case, files, reason) in [
            ("a program", &["a.exe"][..], Some("holds_program · a.exe")),
            (
                "a program beside a video",
                &["a.mkv", "b/a.lnk"],
                Some("holds_program · a.lnk"),
            ),
            ("no video", &["a.nfo"], Some("not_media")),
            (
                "beside a video",
                &["a.mkv", "a.nfo", "a.srt", "a.jpg"],
                None,
            ),
            ("archives", &["a.rar", "a.r00", "a.sfv"], None),
        ] {
            let mut offered = offered(of, World::new(), None).await;
            let [first, second] = offered.names;
            let torrent = (first.to_owned(), of_files(files));
            offered.feed.torrents.lock().unwrap().extend([torrent]);
            offered.round().await;
            let refused = offered.refused();
            let Some(reason) = reason else {
                assert_eq!(refused, [], "{of:?}, {case}");
                assert_eq!(offered.taken(), [first], "{of:?}, {case}");
                continue;
            };
            let cause = match reason {
                "not_media" => RefusalCause::NotMedia,
                _ => RefusalCause::HoldsProgram,
            };
            let refusal = (first.to_owned(), cause, reason.into());
            assert_eq!(refused, [refusal], "{of:?}, {case}");
            assert_eq!(offered.taken(), [second], "{of:?}, {case}");
        }
    }
}

/// A Release refused before reads so in Choose and in `release_explain` given the Title, with
/// one reason: refused for a fault, which no pick takes, or blocked as its download was
/// canceled, which one does.
#[tokio::test]
async fn a_refused_release_reads_refused_in_every_reader() {
    for of in BOTH {
        for fault in [true, false] {
            let offered = offered(of, World::new(), None).await;
            let [first, second] = offered.names;
            if fault {
                let torrent = torrent_of_files("Brasswick", &[("a.exe", b"a")], 16_384);
                let torrent = (first.to_owned(), torrent);
                offered.feed.torrents.lock().unwrap().extend([torrent]);
            }
            offered.round().await;
            let title = json!({ "title_id": offered.title_id });
            if !fault {
                offered.cancel_download(user().caller).await.unwrap();
                offered.round().await;
            }
            let mut list = title.clone();
            if matches!(of, Of::Episode) {
                list["season"] = json!(1);
            }
            let list = offered.call("title_list_releases", list).await;
            let listed = (list["releases"].as_array().unwrap().iter())
                .find(|row| row["name"] == first)
                .unwrap_or_else(|| panic!("{of:?}: not listed: {list:#}"));
            assert_eq!(listed["pickable"], !fault, "{of:?}: {listed:#}");

            let mut input = title;
            input["profile_id"] = json!("up");
            input["releases"] = json!([{ "name": first }, { "name": second }]);
            let explained = offered.call("release_explain", input).await;
            let [best, refused] = [0, 1].map(|at| &explained["releases"][at]);
            assert_eq!(
                (&best["name"], &best["verdict"]),
                (&json!(second), &json!("accept")),
                "{of:?}: {explained:#}"
            );
            assert_eq!(refused["verdict"], "reject", "{of:?}: {refused:#}");
            assert_eq!(
                refused["rules"][0],
                json!({"rule": "refused", "verdict": "reject", "reason": listed["reason"]}),
                "{of:?}"
            );
        }
    }
}

/// A magnet's files are known only once its Download runs: refused then, and removed at once.
/// Files that may be a release's are asked for no more.
#[tokio::test]
async fn a_running_magnet_with_a_program_is_removed_once_its_files_are_known() {
    let file = |name: &str| DownloadFile {
        path: PathBuf::from("/downloads").join(name),
        bytes: 1,
    };
    for of in BOTH {
        for (name, refused) in [("a.exe", true), ("a.mkv", false)] {
            let mut offered = offered(of, World::new(), None).await;
            let [first, second] = offered.names;
            offered.round().await;
            offered.status(DownloadState::Downloading, 0);
            offered.round().await;
            assert_eq!(offered.refused(), [], "{of:?}, {name}: not known yet");

            offered.client.set_files(&id(1), vec![file(name)]);
            offered.round().await;
            if refused {
                let cause = RefusalCause::HoldsProgram;
                let refusal = (first.to_owned(), cause, "holds_program · a.exe".into());
                assert_eq!(offered.refused(), [refusal], "{of:?}, {name}");
                assert_eq!(offered.client.removed(), [id(1)], "{of:?}, {name}");
                offered.round().await;
                assert_eq!(offered.taken(), [first, second], "{of:?}, {name}");
                continue;
            }
            let asked = offered.client.files_calls();
            offered.round().await;
            assert_eq!(offered.client.files_calls(), asked, "{of:?}, {name}");
            assert_eq!(offered.taken(), [first], "{of:?}, {name}");
        }
    }
}

/// 5.2: a torrent may be larger than listed by `security.listed_size_tolerance`, 25% at first.
/// Past it, one read from its torrent file is never added and a magnet is removed. A pick is taken.
#[tokio::test]
async fn a_torrent_larger_than_listed_past_the_tolerance_is_refused_and_the_next_tried() {
    let [first, second] = names(Of::Film);
    for (case, listed, holds, tolerance, picked, refused) in [
        ("at it", Some(1000), 1250, None, false, false),
        ("past it", Some(1000), 1251, None, false, true),
        ("at none", Some(1000), 1000, Some("0%"), false, false),
        ("past none", Some(1000), 1001, Some("0%"), false, true),
        (
            "within one saved",
            Some(1000),
            3000,
            Some("200%"),
            false,
            false,
        ),
        ("no size listed", None, 5000, None, false, false),
        ("listed as nothing", Some(0), 5000, None, false, false),
        ("picked", Some(1000), 5000, None, true, false),
    ] {
        for magnet in [false, true] {
            let case = format!("{case}, magnet {magnet}");
            let found = [first, second].map(|name| Release {
                bytes: listed,
                ..release(name, None)
            });
            let mut offered = offered_with(Of::Film, World::new(), found.to_vec()).await;
            let (engine, saving) = offered.rig.saving_engine(offered.rig.plugins.clone());
            offered.rig.engine = engine;
            if let Some(tolerance) = tolerance {
                saving.save("security.listed_size_tolerance", json!(tolerance));
            }
            if !magnet {
                let data = vec![0; holds];
                let torrent = torrent_of_files(first, &[("a.mkv", &data)], 16_384);
                let mut torrents = offered.feed.torrents.lock().unwrap();
                torrents.insert(first.to_owned(), torrent);
            }
            if picked {
                let input = json!({"title_id": offered.title_id, "release_name": first});
                offered.call("title_set_pick", input).await;
            }
            offered.round().await;
            if magnet {
                assert_eq!(
                    offered.taken(),
                    [first],
                    "{case}: its size is not known yet"
                );
                offered.status(DownloadState::Downloading, 0);
                let file = DownloadFile {
                    path: PathBuf::from("/downloads/a.mkv"),
                    bytes: holds as u64,
                };
                offered.client.set_files(&id(1), vec![file]);
                offered.round().await;
            }
            offered.round().await;

            let causes: Vec<_> = (offered.refused().into_iter())
                .map(|(name, cause, _)| (name, cause))
                .collect();
            let cause = (first.to_owned(), RefusalCause::LargerThanListed);
            assert_eq!(causes, Vec::from_iter(refused.then_some(cause)), "{case}");
            let removed = Vec::from_iter((refused && magnet).then(|| id(1)));
            assert_eq!(offered.client.removed(), removed, "{case}");
            let taken: &[&str] = match (refused, magnet) {
                (true, true) => &[first, second],
                (true, false) => &[second],
                (false, _) => &[first],
            };
            assert_eq!(offered.taken(), taken, "{case}");

            // 4.8: the size is a person's to overrule, also once Bowerbird refused it.
            if refused {
                let input = json!({"title_id": offered.title_id, "release_name": first});
                offered.call("title_set_pick", input).await;
                offered.round().await;
                offered.round().await;
                assert_eq!(offered.taken().last().unwrap(), first, "{case}: picked");
                assert_eq!(offered.refused(), [], "{case}: picked");
            }
        }
    }
}

/// An old store's Part left `needs_help`, a state no longer there, goes back to work at the
/// first round, and its next search takes a Release not refused.
#[tokio::test]
async fn a_part_an_old_build_stopped_after_refusals_goes_back_to_work() {
    for of in BOTH {
        let mut offered = offered(of, World::new(), None).await;
        for name in offered.names {
            let error = OperationError::new(ErrorKind::InvalidInput, "qBittorrent refused it");
            offered.client.fail_adds_of(name, error);
        }
        offered.round().await;
        assert_eq!(offered.title_list_refusals().await.len(), 2, "{of:?}");
        let title_id = offered.title_id.clone();
        offered
            .store
            .call(move |c| {
                let sql = "UPDATE part SET body = json_set(body, '$.state', 'needs_help')
                    WHERE title_id = ?1";
                Ok(c.execute(sql, [title_id.as_str()])?)
            })
            .await
            .unwrap();

        offered.rig.restart();
        offered.round().await;
        assert_eq!(offered.part_state().await, PartState::Missing, "{of:?}");
        let fresh = format!("{}-FRESH", names(of)[0]);
        offered.feed.find(vec![release(&fresh, None)]);
        offered.search().await;
        offered.round().await;
        assert_eq!(offered.taken().last(), Some(&fresh), "{of:?}");
        assert_eq!(offered.part_state().await, PartState::Downloading);
    }
}

/// A season pack its Profile rules out is replaced only by singles covering every episode it
/// still owes. Singles for two of three replace nothing; once a Feed brings the third, all
/// three start.
#[tokio::test]
async fn a_ruled_out_pack_is_replaced_once_singles_cover_every_episode() {
    let single = |n: u32| format!("Ferrowind.S01E0{n}.720p.WEB-DL-GROUP");
    let pack = names(Of::Season)[0];
    let two = [
        release(pack, None),
        release(&single(1), None),
        release(&single(2), None),
    ];
    let mut offered = offered_with(Of::Season, World::new(), two.to_vec()).await;
    offered.downloading_first().await;
    offered.set_profile("low").await;
    offered.round().await;
    assert_eq!(offered.feed.searches(), 2, "searched at once");
    assert_eq!(offered.replaced(), [], "two of three");
    assert_eq!(offered.client.removed(), []);
    assert_eq!(offered.title_list_refusals().await, []);

    offered.feed_brings(&single(3)).await;
    let replaced: Vec<_> = (offered.replaced().into_iter())
        .map(|(what, _, cause, _)| (what, cause))
        .collect();
    assert_eq!(replaced, [(pack.to_owned(), RefusalCause::RuledOut)]);
    assert_eq!(offered.client.removed(), [id(1)]);
    // The episodes the replacement does not hold start in Jobs of their own, next round.
    offered.round().await;
    let mut added = offered.taken();
    added.sort();
    assert_eq!(added, [pack.to_owned(), single(1), single(2), single(3)]);
    // They judged what the replaced Job found, and say so, not the Feed.
    let searched: Vec<(String, String, bool)> = offered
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
        assert_eq!((reason.as_str(), feed), ("3 releases found before", false));
    }
}

impl Offered {
    /// The `n`th Download has all of the first Release's file, `bytes` long.
    fn complete(&self, n: usize, bytes: u64) {
        let path = PathBuf::from(format!("/downloads/{}.mkv", self.names[0]));
        self.client
            .complete(&id(n), vec![DownloadFile { path, bytes }]);
    }

    /// Each Release whose link the Indexer was asked for, in order.
    fn fetched(&self) -> Vec<String> {
        self.feed.fetched.lock().unwrap().clone()
    }

    /// The open `client_unavailable`: its id, Client state and reason.
    async fn client_warning(&self) -> Option<(WarningId, Option<ClientState>, String)> {
        let mut open = self
            .open_warnings(WarningKind::ClientUnavailable)
            .await
            .into_iter();
        let found = open.next();
        assert!(open.next().is_none(), "one at most");
        found.map(|w| (w.id, w.client, w.reason.unwrap_or_default()))
    }
}

/// A Download the client stops on its own error (a full disk, a save path it cannot
/// write) waits for a person and refuses nothing; once the client runs it again, the
/// Warning closes.
#[tokio::test]
async fn a_download_the_client_stops_on_its_own_error_waits() {
    for of in BOTH {
        let mut offered = offered(of, World::new(), None).await;
        tokio::time::pause();
        offered.round().await;
        offered.status(DownloadState::Error, GB);
        offered.round().await;
        let (raised, state, reason) = offered.client_warning().await.unwrap();
        assert_eq!(state, Some(ClientState::Error), "{of:?}");
        assert!(reason.contains(offered.names[0]), "{of:?}: {reason}");
        // Far past the limit: time stopped in the client is not stuck.
        for _ in 0..3 {
            tokio::time::advance(10 * 24 * HOUR).await;
            assert_eq!(offered.check_stuck().await, Some(0), "{of:?}");
        }
        assert_eq!(offered.refused(), [], "{of:?}");
        assert_eq!(offered.client.removed(), [], "{of:?}");
        assert_eq!(offered.taken(), [offered.names[0]], "{of:?}");
        assert_eq!(offered.part_state().await, PartState::Downloading, "{of:?}");
        let (open, ..) = offered.client_warning().await.unwrap();
        assert_eq!(open, raised, "{of:?}: never closed between rounds");

        offered.status(DownloadState::Downloading, 2 * GB);
        offered.round().await;
        assert_eq!(offered.client_warning().await, None, "{of:?}");
        tokio::time::resume();
    }
}

impl Offered {
    /// A round `minutes` after `start`.
    async fn round_at_minute(&self, start: i64, minutes: i64) {
        tokio::time::advance(Duration::from_secs(60)).await;
        self.engine.tick_at(start + minutes * 60).await.unwrap();
    }

    async fn cancel(&self) {
        let (bus, title_id) = (self.bus.clone(), self.title_id.clone());
        self.store
            .call(move |c| {
                let want = want::of_title(c, &title_id)?.unwrap();
                want::cancel(c, &bus, &want.id, "local")
            })
            .await
            .unwrap();
    }
}

/// How many `client_unavailable` were raised and closed.
fn client_warnings(events: &[Event]) -> (usize, usize) {
    let (mut raised, mut closed) = (0, 0);
    for event in events {
        match event {
            Event::WarningRaised { warning } if warning.kind == WarningKind::ClientUnavailable => {
                raised += 1;
            }
            Event::WarningClosed { warning, .. }
                if warning.kind == WarningKind::ClientUnavailable =>
            {
                closed += 1;
            }
            _ => {}
        }
    }
    (raised, closed)
}

fn adds_turned_down() -> OperationError {
    OperationError::new(
        ErrorKind::Unavailable,
        "qBittorrent did not add the torrent",
    )
    .client_state(ClientState::Error)
}

/// A client that will not add is at fault, not the Release: nothing is refused, and one
/// Warning stays open while it lasts, never closed in between. The Job asks the client,
/// and the Indexer for the file, every ten minutes and not every round. A restart
/// forgets the turned-down add: it tries once at once, and the ten minutes count from there.
/// The add that works closes the Warning once.
#[tokio::test]
async fn a_client_that_turns_down_adds_is_asked_every_ten_minutes_under_one_warning() {
    for of in BOTH {
        let mut offered = offered(of, World::new(), None).await;
        let first = offered.names[0];
        tokio::time::pause();
        offered.client.fail_adds(Some(adds_turned_down()));
        let start = common::now();
        offered.round_at_minute(start, 0).await;
        offered.round_at_minute(start, 1).await;
        let (raised, state, reason) = offered.client_warning().await.unwrap();
        assert_eq!(state, Some(ClientState::Error), "{of:?}: turned down");
        assert_eq!(
            reason, "qBittorrent did not add the torrent",
            "{of:?}: turned down"
        );
        assert_eq!(offered.fetched(), [first], "{of:?}: turned down");

        offered.rig.restart();
        offered.round_at_minute(start, 2).await;
        assert_eq!(
            offered.fetched().len(),
            2,
            "{of:?}: restarted, once at once"
        );
        for minute in 3..=11 {
            offered.round_at_minute(start, minute).await;
        }
        assert_eq!(offered.fetched().len(), 2, "{of:?}: nine minutes on");
        offered.round_at_minute(start, 12).await;
        assert_eq!(offered.fetched().len(), 3, "{of:?}: ten minutes on");

        for minute in 13..=62 {
            offered.round_at_minute(start, minute).await;
        }
        assert_eq!(
            offered.fetched().len(),
            8,
            "{of:?}: an hour, at 12, 22, .. 62 minutes"
        );
        assert_eq!(offered.taken().len(), 8, "{of:?}: an hour, each asked");
        let (open, ..) = offered.client_warning().await.unwrap();
        assert_eq!(open, raised, "{of:?}: an hour, the same warning");
        let logged = offered.logged();
        assert_eq!(client_warnings(&logged), (1, 0), "{of:?}: an hour");
        assert_eq!(refused(logged), [], "{of:?}: an hour");
        assert_eq!(offered.title_list_refusals().await, [], "{of:?}: an hour");

        offered.client.fail_adds(None);
        for minute in 63..=71 {
            offered.round_at_minute(start, minute).await;
        }
        let fetched = offered.fetched().len();
        assert_eq!(fetched, 8, "{of:?}: adds again, waits out the ten minutes");
        for minute in 72..=73 {
            offered.round_at_minute(start, minute).await;
        }
        assert_eq!(offered.fetched(), [first; 9], "{of:?}: added");
        assert_eq!(offered.taken(), [first; 9], "{of:?}: added");
        let state = offered.part_state().await;
        assert_eq!(state, PartState::Downloading, "{of:?}: added");
        assert_eq!(offered.client_warning().await, None, "{of:?}: added");
        let logged = offered.logged();
        assert_eq!(client_warnings(&logged), (0, 1), "{of:?}: added");
        assert_eq!(refused(logged), [], "{of:?}: added");
        tokio::time::resume();
    }
}

/// The Warning closes at the round after its last waiting Job is canceled.
#[tokio::test]
async fn the_warning_closes_once_no_job_waits_on_the_client() {
    for of in BOTH {
        let mut offered = offered(of, World::new(), None).await;
        tokio::time::pause();
        offered.client.fail_adds(Some(adds_turned_down()));
        let start = common::now();
        for minute in 0..=25 {
            offered.round_at_minute(start, minute).await;
        }
        assert_eq!(client_warnings(&offered.logged()), (1, 0), "{of:?}");
        offered.cancel().await;
        offered.round_at_minute(start, 26).await;
        assert_eq!(client_warnings(&offered.logged()), (0, 1), "{of:?}");
        assert_eq!(offered.client_warning().await, None, "{of:?}");
        assert_eq!(offered.fetched().len(), 3, "{of:?}");
        tokio::time::resume();
    }
}

impl Offered {
    /// `title_cancel_download` on the Title's running Job, by `caller`.
    async fn cancel_download(&self, caller: Caller) -> Result<Value, OperationError> {
        let title_id = self.title_id.clone();
        let job_id: String = self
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
        let input = json!({ "job_id": job_id });
        self.registry()
            .call(CallContext { caller }, "title_cancel_download", input)
            .await
    }

    /// `job_list`'s newest Job of the Title.
    async fn newest_job(&self) -> Value {
        let input = json!({ "title_id": self.title_id });
        self.call("job_list", input).await["items"][0].clone()
    }
}

/// BEHAVIORS.md 5.15: a canceled Download is removed with its files and its Release blocked.
/// Its Job reads Canceled, naming who canceled, and the next search takes
/// another Release.
#[tokio::test]
async fn a_canceled_download_is_removed_and_its_release_blocked() {
    for of in BOTH {
        let mut offered = offered(of, World::new(), None).await;
        let [first, second] = offered.names;
        let ada = offered.person("Ada").await;
        let early = offered.cancel_download(ada.clone()).await.unwrap_err();
        let kind = early.kind;
        assert_eq!(kind, ErrorKind::Conflict, "{of:?}: nothing to cancel yet");
        offered.round().await;
        offered.cancel_download(ada).await.unwrap();
        let removed = offered.client.removed();
        assert_eq!(removed, [], "{of:?}: asked, the worker does it");

        offered.round().await;
        assert_eq!(offered.client.removed(), [id(1)], "{of:?}: canceled");
        let kept = offered.client.kept_files();
        assert_eq!(kept, [], "{of:?}: canceled, with its files");
        let canceled = "canceled · download stopped by hand".to_owned();
        assert_eq!(
            offered.refused(),
            [(first.to_owned(), RefusalCause::Canceled, canceled)],
            "{of:?}: canceled, logged"
        );
        let refusals = offered.count("SELECT count(*) FROM refusal").await;
        assert_eq!(refusals, 1, "{of:?}: canceled");
        offered.round().await;
        assert_eq!(offered.taken(), [first], "{of:?}: nothing at once");
        let state = offered.part_state().await;
        assert_eq!(state, PartState::Missing, "{of:?}: canceled");
        let job = offered.newest_job().await;
        assert_eq!(job["state"], "failed", "{of:?}: canceled: {job:#}");
        let by_ada = json!({ "by": { "name": "Ada", "removed": false } });
        assert_eq!(job["canceled"], by_ada, "{of:?}: canceled: {job:#}");

        offered.search().await;
        offered.round().await;
        assert_eq!(offered.taken(), [first, second], "{of:?}: searched again");
        let state = offered.part_state().await;
        assert_eq!(state, PartState::Downloading, "{of:?}: searched again");
    }
}

/// Both Releases vanish and a person forgets the first one's Refusal: that searches at once, and
/// takes the first again and places it. The failed Job reads it forgotten and the second refused.
#[tokio::test]
async fn a_refusal_forgotten_and_its_release_placed_reads_forgotten() {
    let offered = offered(Of::Film, World::new(), None).await;
    let [first, second] = offered.names;
    offered.round().await;
    for n in [1, 2] {
        offered.client.forget(&id(n));
        offered.round().await;
    }

    let mut input = json!({ "title_id": offered.title_id });
    let listed = offered.call("title_list_refusals", input.clone()).await;
    let refusals = listed["refusals"].as_array().unwrap();
    assert_eq!(refusals.len(), 2, "{listed}");
    let of_first = (refusals.iter()).find(|refusal| refusal["release_name"] == first);
    input["refusal_ids"] = json!([of_first.unwrap()["id"]]);
    let answer = offered.call("title_clear_refusals", input).await;
    assert_eq!(answer["change"], "1 refusal forgotten", "{answer}");
    assert_eq!(answer["jobs"].as_array().unwrap().len(), 1, "{answer}");
    offered.round().await;
    assert_eq!(offered.taken(), [first, second, first], "taken again");
    offered.complete(3, 4 * GB);
    offered.round().await;
    offered.round().await;

    let input = json!({ "title_id": offered.title_id });
    let listed = offered.call("job_list", input).await;
    let placed = &listed["items"][0];
    assert_eq!(placed["state"], "succeeded", "{listed:#}");
    assert_eq!(placed["release_name"], first, "{listed:#}");
    let input = json!({ "job_id": listed["items"][1]["id"] });
    let got = offered.call("job_get", input).await;
    assert_eq!(got["job"]["state"], "failed", "{got:#}");
    let refusals: Vec<(String, bool)> = (got["refusals"].as_array().unwrap().iter())
        .map(|refusal| {
            let name = refusal["release_name"].as_str().unwrap().to_owned();
            (name, refusal["forgotten"].as_bool().unwrap())
        })
        .collect();
    let forgotten = [(first.to_owned(), true), (second.to_owned(), false)];
    assert_eq!(refusals, forgotten, "{got:#}");
}

/// BEHAVIORS.md 5.15: a cancel is refused from the client's last byte, before the worker's next
/// round, and one asked before it is too late once the Download completes: it is placed.
#[tokio::test]
async fn a_download_that_completes_is_placed_whether_its_cancel_came_before_or_after() {
    for of in BOTH {
        for before in [false, true] {
            let case = format!("{of:?}, canceled before completing: {before}");
            let mut offered = offered(of, World::new(), None).await;
            offered.round().await;
            if before {
                offered.cancel_download(user().caller).await.unwrap();
                offered.complete(1, 4 * GB);
            } else {
                offered.complete(1, 4 * GB);
                let refused = offered.cancel_download(user().caller).await.unwrap_err();
                assert_eq!(
                    (refused.kind, refused.message.as_str()),
                    (ErrorKind::Conflict, want::MOVING),
                    "{case}"
                );
            }
            for _ in 0..3 {
                offered.round().await;
            }
            let job = offered.newest_job().await;
            assert_eq!(job["state"], "succeeded", "{case}: {job:#}");
            assert_eq!(offered.client.removed(), [], "{case}");
            assert_eq!(offered.refused(), [], "{case}");
        }
    }
}

/// What happens after a stuck Download was canceled while the client did not answer.
#[derive(Debug, Clone, Copy, PartialEq)]
enum After {
    Answers,
    RestartThenAnswers,
    RemovedByHand,
}

/// A stuck Download is given up on while the client does not answer its removal. Once the client
/// answers, it is still removed, as no Job holds it; the hold is stored, so a restart
/// in between changes nothing. One a person removed by hand meanwhile asks for no removal.
#[tokio::test]
async fn a_stuck_download_canceled_while_the_client_is_down_is_removed_later() {
    for after in [
        After::Answers,
        After::RestartThenAnswers,
        After::RemovedByHand,
    ] {
        let mut offered = offered(Of::Film, World::new(), None).await;
        offered.stuck_for(LIMIT).await;
        // The removal's first call does not get an answer.
        offered.client.fail_files(Some(OperationError::new(
            ErrorKind::Unavailable,
            "connection reset",
        )));
        assert_eq!(offered.check_stuck().await, Some(1), "{after:?}");
        assert_eq!(offered.refused().len(), 1, "{after:?}: given up on");
        assert_eq!(offered.client.removed(), [], "{after:?}: not answered");

        match after {
            After::Answers => {}
            After::RestartThenAnswers => offered.rig.restart(),
            After::RemovedByHand => offered.client.forget(&id(1)),
        }
        offered.client.fail_files(None);
        // Five rounds an hour apart, each with one two days on.
        for _ in 0..5 {
            tokio::time::advance(HOUR).await;
            offered.round().await;
            offered.round_after(2 * 86_400).await;
        }
        let removed = match after {
            After::RemovedByHand => vec![],
            _ => vec![id(1)],
        };
        assert_eq!(offered.client.removed(), removed, "{after:?}: answered");
        assert_eq!(offered.refused(), [], "{after:?}: answered");
        tokio::time::resume();
    }
}

/// How a person changes what the Title's Profile takes.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Change {
    /// To another Profile, which takes 720p only.
    Switch,
    /// The 1080p Level's maximum cut below the running Download.
    Edit,
}

/// `up`'s Levels as [`Change::Edit`] leaves them.
fn cut() -> Value {
    json!([{ "resolution": "1080p", "max": "1GB/h" }, { "resolution": "720p" }])
}

impl Offered {
    /// `title_set_profile` gives the Title `profile_id`.
    async fn set_profile(&self, profile_id: &str) {
        let input = json!({ "title_id": self.title_id, "profile_id": profile_id });
        self.call("title_set_profile", input).await;
    }

    /// Profile `id` with `levels` and `description`, the rest as saved.
    fn edited(&self, id: &str, levels: Value, description: Option<&str>) -> Profile {
        let mut profile = self.save.borrow()[&ProfileId::new(id)].clone();
        profile.levels = serde_json::from_value(levels).unwrap();
        profile.description = description.map(str::to_owned);
        profile
    }

    /// Saves Profile `id` with `levels` and `description`, the rest as it was, after asking
    /// how many running Downloads the save rules out.
    async fn edit_profile(&self, id: &str, levels: Value, description: Option<&str>) -> u32 {
        let edited = self.edited(id, levels, description);
        let id = ProfileId::new(id);
        let ruled_out = self.engine.ruled_out_by_edit(&id, &edited).await.unwrap();
        let mut profiles = (**self.save.borrow()).clone();
        profiles.insert(id, edited);
        self.save.send(Arc::new(profiles)).unwrap();
        ruled_out
    }

    /// Makes `change`, which rules out the running first Release. An edit's save says it rules
    /// out one.
    async fn rule_out(&mut self, change: Change) {
        match change {
            Change::Switch => self.set_profile("low").await,
            Change::Edit => {
                let ruled_out = self.edit_profile("up", cut(), None).await;
                assert_eq!(ruled_out, 1, "the save rules out one");
                let _ = self.replaced();
                self.round().await;
                assert_eq!(self.replaced(), [], "saved without its searches");
                let ids = [ProfileId::new("up")].into();
                let searched = self.engine.search_tuned(Vec::new(), ids, "local").await;
                searched.unwrap();
            }
        }
    }

    /// The first Release sent and downloading.
    async fn downloading_first(&self) {
        self.round().await;
        self.status(DownloadState::Downloading, GB);
        self.round().await;
        assert_eq!(self.taken(), [self.names[0]], "downloading");
    }

    /// After a change named `step`: the running Download stays, and nothing is searched.
    async fn assert_kept(&mut self, step: &str) {
        self.round().await;
        assert_eq!(self.feed.searches(), 1, "{step}");
        assert_eq!(self.replaced(), [], "{step}");
        assert_eq!(self.client.removed(), [], "{step}");
        assert_eq!(self.taken(), [self.names[0]], "{step}");
    }
}

/// BEHAVIORS.md 2.13: a Profile change, by a switch or a saved edit of its Levels that starts its
/// searches, judges a running Download again; one saved without them leaves it. One ruled out is
/// replaced at once by one known that fits, and not refused. That one is judged afresh, not by
/// the verdict on the one it replaced.
#[tokio::test]
async fn a_profile_change_ruling_out_a_running_download_replaces_it_with_one_known() {
    for of in BOTH {
        for change in [Change::Switch, Change::Edit] {
            let case = format!("{of:?}, {change:?}");
            let mut offered = offered(of, World::new(), None).await;
            let [first, second] = offered.names;
            offered.downloading_first().await;

            offered.rule_out(change).await;
            offered.round().await;
            let replaced = offered.replaced_by();
            let expected = offered.first_by_second(RefusalCause::RuledOut);
            assert_eq!(replaced, expected, "{case}: ruled out");
            assert_eq!(offered.client.removed(), [id(1)], "{case}: ruled out");
            assert_eq!(offered.taken(), [first, second], "{case}: ruled out");
            let state = offered.part_state().await;
            assert_eq!(state, PartState::Downloading, "{case}: ruled out");
            assert_eq!(
                offered.title_list_refusals().await,
                [],
                "{case}: not refused"
            );
            assert_eq!(offered.flags().await, Value::Null, "{case}: replaced");

            offered.status_of(2, DownloadState::Downloading, GB);
            let other = second.replace("GROUP", "OTHER");
            let found = [first, second, &other].map(|name| release(name, None));
            offered.feed.find(found.to_vec());
            offered.round_after(25 * 3_600).await;
            assert_eq!(offered.replaced_by(), [], "{case}: a day on");
            assert_eq!(offered.taken(), [first, second], "{case}: a day on");
        }
    }
}

/// The plan of a Profile change names the running Download it rules out, which the save then
/// replaces, and one another change of the same save stops only once.
#[tokio::test]
async fn a_profile_changes_plan_names_the_running_download_it_rules_out() {
    for of in BOTH {
        let offered = offered(of, World::new(), None).await;
        let [first, second] = offered.names;
        offered.downloading_first().await;
        let input = |profile_id: &str, more: Value| {
            let mut input = json!({ "title_id": offered.title_id, "profile_id": profile_id });
            (input.as_object_mut().unwrap()).extend(more.as_object().unwrap().clone());
            input
        };
        let names = |plan: &Value, field: &str| -> Vec<String> {
            (plan[field].as_array().unwrap().iter())
                .map(|one| one["release_name"].as_str().unwrap().to_owned())
                .collect()
        };
        for (profile_id, ruled_out) in [("low", vec![first]), ("high", vec![]), ("up", vec![])] {
            let plan = input(profile_id, json!({ "plan": true }));
            let plan = offered.call("title_update", plan).await;
            assert_eq!(names(&plan, "ruled_out"), ruled_out, "{of:?}, {profile_id}");
            assert_eq!(names(&plan, "canceled"), [""; 0], "{of:?}, {profile_id}");
        }
        let picks = input("low", json!({ "plan": true, "release_names": [second] }));
        let plan = offered.call("title_update", picks).await;
        assert_eq!(names(&plan, "canceled"), [first], "{of:?}: a pick stops it");
        assert_eq!(names(&plan, "ruled_out"), [""; 0], "{of:?}: named once");
        offered.round().await;
        assert_eq!(offered.client.removed(), [], "{of:?}: only plans");

        let saved = offered.call("title_update", input("low", json!({}))).await;
        assert_eq!(names(&saved, "ruled_out"), [first], "{of:?}: saved");
        offered.round().await;
        assert_eq!(offered.client.removed(), [id(1)], "{of:?}: as planned");
        assert_eq!(offered.taken(), [first, second], "{of:?}: as planned");
    }
}

/// With nothing else that fits, the ruled-out Download keeps running and its Title is flagged:
/// the change searches once, and then a Feed's Release that fits takes its place. A restart
/// keeps the flag.
#[tokio::test]
async fn a_ruled_out_download_with_nothing_else_stays_flagged_until_a_feed_brings_one() {
    for of in BOTH {
        for (change, restart) in [
            (Change::Switch, false),
            (Change::Switch, true),
            (Change::Edit, true),
        ] {
            let case = format!("{of:?}, {change:?}, restart: {restart}");
            let only = vec![release(names(of)[0], None)];
            let mut offered = offered_with(of, World::new(), only).await;
            let [first, second] = offered.names;
            offered.downloading_first().await;
            assert_eq!(offered.feed.searches(), 1, "{case}: downloading");

            offered.rule_out(change).await;
            offered.round().await;
            assert_eq!(offered.feed.searches(), 2, "{case}: searched at once");
            offered.round().await;
            assert_eq!(offered.feed.searches(), 2, "{case}: once");
            let flags = json!(["search_again"]);
            assert_eq!(offered.flags().await, flags, "{case}: flagged");
            assert_eq!(offered.replaced(), [], "{case}: nothing else");
            assert_eq!(offered.client.removed(), [], "{case}: nothing else");
            assert_eq!(
                offered.title_list_refusals().await,
                [],
                "{case}: nothing else"
            );
            if change == Change::Edit {
                let (up, again) = (
                    ProfileId::new("up"),
                    offered.edited("up", cut(), Some("renamed")),
                );
                let ruled_out = offered.engine.ruled_out_by_edit(&up, &again).await;
                assert_eq!(
                    ruled_out.unwrap(),
                    0,
                    "{case}: an edit keeping the levels rules out none"
                );
            }

            if restart {
                offered.rig.restart();
            }
            offered.find_both();
            offered.round_after(25 * 3_600).await;
            assert_eq!(offered.feed.searches(), 2, "{case}: no daily search");
            offered.feed_brings(second).await;
            let replaced = offered.replaced_by();
            let expected = offered.first_by_second(RefusalCause::RuledOut);
            assert_eq!(replaced, expected, "{case}: from a feed");
            assert_eq!(offered.taken(), [first, second], "{case}: from a feed");
            assert_eq!(
                offered.title_list_refusals().await,
                [],
                "{case}: not refused"
            );
            assert_eq!(offered.flags().await, Value::Null, "{case}: replaced");
        }
    }
}

/// A change the running Download still fits keeps it, searches nothing and logs nothing, and an
/// edit's save says it rules out none: Levels it fits, a description alone, points (which rank,
/// not take), another Profile that takes it. An edit with invalid Levels counts nothing and
/// fails nothing, so the save refuses it at the field by the item's own check.
#[tokio::test]
async fn a_change_that_still_takes_a_running_download_keeps_it() {
    let mut offered = offered(Of::Film, World::new(), None).await;
    offered.downloading_first().await;
    let _ = offered.replaced();

    let crossed = json!([{ "resolution": "1080p", "min": "50GB/h", "max": "5GB/h" }]);
    let invalid = offered.edited("up", crossed, None);
    let up = ProfileId::new("up");
    let ruled_out = offered.engine.ruled_out_by_edit(&up, &invalid).await;
    assert_eq!(ruled_out.ok(), Some(0), "invalid levels");

    let widened = json!([
        { "resolution": "1080p", "max": "50GB/h" },
        { "resolution": "720p" },
    ]);
    let ruled_out = offered.edit_profile("up", widened.clone(), None).await;
    assert_eq!(ruled_out, 0, "Levels widened");
    offered.assert_kept("Levels widened").await;
    let ruled_out = offered.edit_profile("up", widened, Some("renamed")).await;
    assert_eq!(ruled_out, 0, "description");
    offered.assert_kept("description").await;

    *offered.scoring.lock().unwrap() = Scoring {
        upscaled: -5_000,
        on_target: 5_000,
        ..Scoring::default()
    };
    offered.assert_kept("points").await;

    offered.set_profile("also-up").await;
    offered.assert_kept("another profile").await;
}

/// A Profile kept for one Release never passes the next unjudged: back on that Profile, a
/// restart before the replacement was judged judges it, and replaces it once a search finds
/// one that fits.
#[tokio::test]
async fn a_restart_judges_a_replacement_under_the_profile_its_release_never_fit() {
    for of in BOTH {
        let mut offered = offered(of, World::new(), None).await;
        let [first, second] = offered.names;
        offered.set_profile("high").await;
        offered.round().await;
        offered.status(DownloadState::Downloading, GB);
        offered.round().await;
        // Unlisted, the replacement is not judged before the restart.
        offered.client.add_unlisted(true);
        offered.set_profile("low").await;
        offered.round().await;
        assert_eq!(offered.replaced_by().len(), 1, "{of:?}");

        offered.set_profile("high").await;
        offered.rig.restart();
        offered.status_of(2, DownloadState::Downloading, GB);
        let other = first.replace("GROUP", "OTHER");
        let found = [second, &other].map(|name| release(name, None));
        offered.feed.find(found.to_vec());
        offered.round().await;
        assert_eq!(
            offered.replaced_by(),
            [(second.to_owned(), other, RefusalCause::RuledOut)],
            "{of:?}"
        );
    }
}
