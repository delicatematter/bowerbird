//! The Torznab stub through Bowerbird's real client.
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]

use std::time::Duration;

use bowerbird_core::id::IndexerId;
use bowerbird_core::{ErrorKind, OperationError};
use bowerbird_http::{HttpClient, HttpSettings};
use bowerbird_stubs::{QbittorrentStubSettings, StubSettings, Stubs};
use bowerbird_torznab::{Indexer, Torznab};

/// The stub answers `/busy/600/api` 429 once and normally after, so a second call that
/// reached it would succeed.
#[tokio::test]
async fn an_indexer_answering_429_is_left_alone_for_its_retry_after() {
    let downloads = tempfile::tempdir().unwrap();
    let stubs = Stubs::start(StubSettings {
        host: [127, 0, 0, 1].into(),
        tmdb_port: 0,
        torznab_port: 0,
        qbittorrent_port: 0,
        jellyfin_port: 0,
        radarr_port: 0,
        sonarr_port: 0,
        qbittorrent: QbittorrentStubSettings {
            downloads: downloads.path().to_owned(),
            min_duration: Duration::ZERO,
            max_duration: Duration::ZERO,
        },
        feed_every: Duration::from_secs(20),
        arr_files: None,
    })
    .await
    .unwrap();
    let http = HttpClient::new(&HttpSettings {
        per_host_interval_ms: 0,
        ..HttpSettings::default()
    })
    .unwrap();
    let indexer: Indexer = serde_json::from_value(
        serde_json::json!({"url": format!("{}busy/600/", stubs.torznab_url())}),
    )
    .unwrap();
    let torznab = Torznab::new(IndexerId::new("busy"), indexer, http).unwrap();

    for call in ["the 429", "the call after"] {
        let error = OperationError::from(torznab.capabilities().await.unwrap_err());
        assert_eq!(error.kind, ErrorKind::Unavailable, "{call}: {error:?}");
        let seconds: Option<u64> = error
            .message
            .strip_prefix("Indexer busy asked Bowerbird to wait; it is left alone for another ")
            .and_then(|rest| rest.strip_suffix('s'))
            .and_then(|seconds| seconds.parse().ok());
        assert!(
            seconds.is_some_and(|s| (590..=600).contains(&s)),
            "{call}: {}",
            error.message
        );
    }
}

/// The Feed through the real client: an empty search, newest first, a page at a time.
#[tokio::test]
async fn the_feed_is_read_newest_first_a_page_at_a_time() {
    let downloads = tempfile::tempdir().unwrap();
    let stubs = Stubs::start(StubSettings {
        host: [127, 0, 0, 1].into(),
        tmdb_port: 0,
        torznab_port: 0,
        qbittorrent_port: 0,
        jellyfin_port: 0,
        radarr_port: 0,
        sonarr_port: 0,
        qbittorrent: QbittorrentStubSettings {
            downloads: downloads.path().to_owned(),
            min_duration: Duration::ZERO,
            max_duration: Duration::ZERO,
        },
        feed_every: Duration::from_millis(1),
        arr_files: None,
    })
    .await
    .unwrap();
    // Held, or a Release published between the two pages shifts the second (#223).
    stubs.hold_feed(Duration::from_millis(250));
    let http = HttpClient::new(&HttpSettings {
        per_host_interval_ms: 0,
        ..HttpSettings::default()
    })
    .unwrap();
    let indexer: Indexer = serde_json::from_value(
        serde_json::json!({"url": format!("{}quiet/", stubs.torznab_url())}),
    )
    .unwrap();
    let torznab = Torznab::new(IndexerId::new("stubs"), indexer, http).unwrap();
    let first = torznab.feed(0).await.unwrap();
    let second = torznab.feed(1).await.unwrap();
    assert_eq!((first.len(), second.len()), (100, 100), "full pages");
    let dates = |page: &[bowerbird_core::Release]| -> Vec<String> {
        page.iter().filter_map(|r| r.published_at.clone()).collect()
    };
    assert!(
        dates(&first).last() >= dates(&second).first(),
        "newest first"
    );
}
