//! Bowerbird's client for Radarr's metadata service against its Stub: the catalogue's
//! films, and the answers recorded from the real service for the rest.
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]

use std::time::Duration;

use bowerbird_cache::{CacheSettings, Caches};
use bowerbird_core::plugin::{MetadataSource, TitleQuery};
use bowerbird_core::{ErrorKind, ExternalIds, Kind};
use bowerbird_http::{HttpClient, HttpSettings};
use bowerbird_radarr_metadata::{RadarrMetadata, RadarrMetadataSettings};
use bowerbird_stubs::{QbittorrentStubSettings, StubSettings, Stubs};

struct Running {
    radarr: RadarrMetadata,
    _stubs: Stubs,
    _dir: tempfile::TempDir,
}

async fn radarr() -> Running {
    let dir = tempfile::tempdir().unwrap();
    let stubs = Stubs::start(StubSettings {
        host: [127, 0, 0, 1].into(),
        tmdb_port: 0,
        torznab_port: 0,
        qbittorrent_port: 0,
        jellyfin_port: 0,
        radarr_port: 0,
        sonarr_port: 0,
        qbittorrent: QbittorrentStubSettings {
            downloads: dir.path().join("downloads"),
            min_duration: Duration::ZERO,
            max_duration: Duration::ZERO,
        },
        feed_every: Duration::from_secs(20),
        arr_files: None,
    })
    .await
    .unwrap();
    let caches = Caches::new(CacheSettings {
        dir: dir.path().join("cache"),
        ..CacheSettings::default()
    });
    let http = HttpClient::new(&HttpSettings {
        per_host_interval_ms: 0,
        ..HttpSettings::default()
    })
    .unwrap();
    let settings = RadarrMetadataSettings {
        url: stubs.radarr_metadata_url(),
        ..RadarrMetadataSettings::default()
    };
    Running {
        radarr: RadarrMetadata::new(settings, http, &caches).unwrap(),
        _stubs: stubs,
        _dir: dir,
    }
}

fn tmdb(id: u64) -> ExternalIds {
    ExternalIds {
        tmdb_id: Some(id),
        ..ExternalIds::default()
    }
}

#[tokio::test]
async fn a_remake_has_its_own_id_and_year() {
    let running = radarr().await;
    let query = TitleQuery {
        kind: Kind::Film,
        name: "The Lion King".into(),
        year: None,
    };
    let found = running.radarr.search(&query).await.unwrap();
    let kings: Vec<(Option<u16>, Option<u64>)> = found
        .iter()
        .filter(|film| film.name == "The Lion King")
        .map(|film| (film.year, film.ids.tmdb_id))
        .collect();
    assert_eq!(
        kings,
        [(Some(1994), Some(8587)), (Some(2019), Some(420818))]
    );
    let remake = running
        .radarr
        .lookup(Kind::Film, &tmdb(420818))
        .await
        .unwrap();
    assert_eq!(remake.year, Some(2019));
    assert_eq!(remake.ids.imdb_id.as_deref(), Some("tt99610509"));
}

#[tokio::test]
async fn a_catalogue_film_is_found_by_imdb_id_and_a_show_is_refused() {
    let running = radarr().await;
    let imdb = ExternalIds {
        imdb_id: Some("tt1160419".into()),
        ..ExternalIds::default()
    };
    let dune = running.radarr.lookup(Kind::Film, &imdb).await.unwrap();
    assert_eq!(dune.ids.tmdb_id, Some(438631));
    assert_eq!(dune.parts[0].running_minutes, Some(120), "the catalogue's");
    let show = running
        .radarr
        .lookup(Kind::Show, &tmdb(1396))
        .await
        .unwrap_err();
    assert_eq!(show.kind, ErrorKind::InvalidInput);
    let missing = running
        .radarr
        .lookup(Kind::Film, &tmdb(999_999_999))
        .await
        .unwrap_err();
    assert_eq!(missing.kind, ErrorKind::NotFound);
}
