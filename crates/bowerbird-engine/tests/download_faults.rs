//! #159 5.2: a Release the client will not take, or a Download that stalls, fails,
//! disappears or arrives far smaller than promised, is refused, never chosen again, and the
//! next best tried at once. Each fault, for a film and for a show's episode.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers, outside #[test] functions"
)]

mod common;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use bowerbird_core::fake::{FakeFeed, FakeMetadataSource};
use bowerbird_core::id::{IndexerId, ProfileId, ReleaseId, TitleId, UserId};
use bowerbird_core::plugin::{
    ClientDownloadId, DownloadFigures, DownloadFile, DownloadState, PartMetadata, ReleaseDates,
    TitleMetadata, TorrentFile,
};
use bowerbird_core::{
    CallContext, Caller, DownloadLink, ErrorKind, Event, ExternalIds, InfoHash, Kind,
    OperationError, PartState, RefusalCause, Registry, Release, Scope, TorrentHashes,
};
use bowerbird_engine::{Engine, Plugins};
use bowerbird_store::want::{self, NewWant};
use common::World;
use tokio::sync::broadcast;

const GB: u64 = 1_000_000_000;

#[derive(Debug, Clone, Copy)]
enum Of {
    Film,
    Episode,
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
    }
}

fn release(name: &str, info_hash: Option<&InfoHash>) -> Release {
    Release {
        id: ReleaseId::of(&IndexerId::new("fake"), name),
        indexer_id: IndexerId::new("fake"),
        name: name.into(),
        link: DownloadLink::marked(
            "magnet:?xt=urn:btih:0000000000000000000000000000000000000001",
            &bowerbird_core::Access::default(),
        ),
        bytes: Some(4 * GB),
        seeders: Some(5),
        peers: None,
        published_at: None,
        ids: ExternalIds::default(),
        info_url: None,
        info_hash: info_hash.cloned(),
        seed_rule: None,
    }
}

fn ferrowind() -> Arc<FakeMetadataSource> {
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
            parts: vec![PartMetadata {
                absolute: None,
                running_minutes: None,
                season: Some(1),
                number: Some(1),
                name: None,
                release_dates: ReleaseDates {
                    air: Some("2021-03-04".into()),
                    ..ReleaseDates::default()
                },
            }],
            poster: None,
            aliases: Vec::new(),
            original_name: None,
            overview: None,
            facts: Default::default(),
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
}

/// A missing film or episode offered both of [`names`], each listed with `info_hash`;
/// nothing added yet.
async fn offered(of: Of, world: World, info_hash: Option<&InfoHash>) -> Offered {
    let names = names(of);
    let feed = FakeFeed::finding(names.iter().map(|name| release(name, info_hash)).collect());
    let plugins = Plugins {
        metadata_source: ferrowind(),
        indexers: common::indexers(vec![("fake", feed.clone())]),
        profiles: common::profiles(serde_json::json!({"up": {
            "levels": [{ "resolution": "1080p" }, { "resolution": "720p" }],
            "choose_after_hours": 0,
        }})),
        ..world.plugins()
    };
    let engine = world.engine(world.settings(), plugins);
    let events = world.bus.subscribe();
    let title_id = match of {
        Of::Film => {
            let (want, _) = world
                .matched_film("Quillon", 2019, "up", PartState::Missing, None)
                .await;
            engine.search_title(want.title.id.clone()).await.unwrap();
            want.title.id
        }
        Of::Episode => {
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
    /// second is downloading in its place. The second then fails too, and a fresh search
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
        self.world.client.set_status(
            &second_id,
            DownloadState::Failed,
            0.0,
            DownloadFigures::default(),
        );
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
                "qBittorrent did not add the torrent",
            ),
        );
        offered.tick().await;
        assert_eq!(offered.world.client.removed(), [], "{of:?}: never added");
        offered
            .assert_next_tried(
                RefusalCause::NotAdded,
                "qBittorrent did not add the torrent",
            )
            .await;
    }
}

#[tokio::test]
async fn a_download_the_client_reports_failed_tries_the_next() {
    for of in BOTH {
        let mut offered = offered(of, World::new(), None).await;
        offered.tick().await;
        offered.world.client.set_status(
            &id(1),
            DownloadState::Failed,
            0.3,
            DownloadFigures::default(),
        );
        offered.tick().await;
        assert_eq!(offered.world.client.removed(), [id(1)], "{of:?}");
        offered
            .assert_next_tried(RefusalCause::Failed, "failed in the download client")
            .await;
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
        assert_eq!(offered.world.client.removed(), [id(1)], "{of:?}");
        offered
            .assert_next_tried(RefusalCause::Short, "0.9 GB of 4.0 GB")
            .await;
    }
}

#[tokio::test]
async fn a_download_without_progress_past_the_give_up_time_tries_the_next() {
    for of in BOTH {
        let mut offered = offered(of, World::new(), None).await;
        tokio::time::pause();
        offered.tick().await;
        let status = |state, bytes_done| {
            let figures = DownloadFigures {
                bytes: Some(4 * GB),
                bytes_done: Some(bytes_done),
                ..DownloadFigures::default()
            };
            offered.world.client.set_status(&id(1), state, 0.1, figures);
        };
        status(DownloadState::Downloading, GB / 10);
        offered.tick().await;
        // Paused, then queued, in the client for hours: waiting on the client, not stalled.
        tokio::time::advance(Duration::from_secs(30 * 60)).await;
        status(DownloadState::Paused, GB / 10);
        offered.tick().await;
        tokio::time::advance(Duration::from_secs(120 * 60)).await;
        status(DownloadState::Queued, GB / 10);
        offered.tick().await;
        status(DownloadState::Downloading, GB / 10);
        tokio::time::advance(Duration::from_secs(59 * 60)).await;
        offered.tick().await;
        assert_eq!(offered.refused(), [], "{of:?}: 59 minutes downloading");
        assert_eq!(offered.added().len(), 1);

        tokio::time::advance(Duration::from_secs(60)).await;
        offered.tick().await;
        assert_eq!(offered.world.client.removed(), [id(1)], "{of:?}");
        offered
            .assert_next_tried(RefusalCause::Stalled, "stalled: no progress for 60 minutes")
            .await;
        tokio::time::resume();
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
