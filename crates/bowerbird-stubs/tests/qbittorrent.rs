//! The qBittorrent stub through Bowerbird's real client.
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]

use std::path::Path;
use std::time::Duration;

use bowerbird_core::id::{IndexerId, ReleaseId};
use bowerbird_core::plugin::{ClientDownloadId, DownloadClient, DownloadState, FetchedLink};
use bowerbird_core::{DownloadLink, ExternalIds, FilledLink, OperationError, Release};
use bowerbird_http::{HttpClient, HttpSettings};
use bowerbird_qbittorrent::{Qbittorrent, QbittorrentSettings};
use bowerbird_stubs::{QbittorrentStubSettings, StubSettings, Stubs};

const TAKES: Duration = Duration::from_millis(300);

fn release(name: &str) -> Release {
    // Any v1 hash will do; the stub only needs it unique.
    let hash = format!("{:0>40}", name.len());
    Release {
        id: ReleaseId::of(&IndexerId::new("stubs"), name),
        indexer_id: IndexerId::new("stubs"),
        name: name.to_owned(),
        link: DownloadLink::marked(
            &format!("magnet:?xt=urn:btih:{hash}&dn={name}"),
            &bowerbird_core::Access::default(),
        ),
        bytes: Some(1 << 30),
        seeders: None,
        peers: None,
        published_at: None,
        categories: Vec::new(),
        ids: ExternalIds::default(),
        info_url: None,
    }
}

async fn add(client: &Qbittorrent, name: &str) -> Result<ClientDownloadId, OperationError> {
    let release = release(name);
    let fetched = FetchedLink::Magnet(FilledLink::received(release.link.as_str()));
    client.add(&release, fetched).await
}

#[tokio::test]
async fn downloads_run_one_at_a_time_in_the_order_added() {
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
            min_duration: TAKES,
            max_duration: TAKES,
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
    let client = Qbittorrent::new(
        QbittorrentSettings {
            url: Some(stubs.qbittorrent_url()),
            ..QbittorrentSettings::default()
        },
        http,
    )
    .unwrap()
    .unwrap();

    let first = add(&client, "First.2020.1080p").await.unwrap();
    let second = add(&client, "Second.Film.2021.1080p").await.unwrap();
    let state = async |id| client.status(id).await.unwrap().state;
    assert_eq!(state(&first).await, DownloadState::Downloading);
    assert_eq!(
        state(&second).await,
        DownloadState::Queued,
        "waits its turn"
    );

    let done = bowerbird_stubs::wait::until("the first completed", TAKES * 20, async || {
        let status = client.status(&first).await.unwrap();
        if status.state == DownloadState::Completed {
            Ok(status)
        } else {
            Err(format!("{status:?}"))
        }
    })
    .await
    .unwrap();
    let file = &done.files[0].path;
    assert_eq!(
        file,
        &downloads
            .path()
            .join("First.2020.1080p/First.2020.1080p.mkv"),
        "a placeholder named after the Release"
    );
    assert!(Path::new(file).is_file(), "written on completion");
    assert_eq!(
        state(&second).await,
        DownloadState::Downloading,
        "next in line"
    );
}
