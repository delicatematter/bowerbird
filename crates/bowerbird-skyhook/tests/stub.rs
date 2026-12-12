//! Bowerbird's Skyhook client against the Skyhook Stub: the catalogue's shows, and the
//! answers recorded from the real Skyhook for the rest.
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]

use std::time::Duration;

use bowerbird_cache::{CacheSettings, Caches};
use bowerbird_core::plugin::{MetadataSource, TitleQuery};
use bowerbird_core::{ErrorKind, ExternalIds, Kind};
use bowerbird_http::{HttpClient, HttpSettings};
use bowerbird_skyhook::{Skyhook, SkyhookSettings};
use bowerbird_stubs::{QbittorrentStubSettings, StubSettings, Stubs};

struct Running {
    skyhook: Skyhook,
    _stubs: Stubs,
    _dir: tempfile::TempDir,
}

async fn skyhook() -> Running {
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
    let settings = SkyhookSettings {
        url: stubs.skyhook_url(),
        ..SkyhookSettings::default()
    };
    Running {
        skyhook: Skyhook::new(settings, http, &caches).unwrap(),
        _stubs: stubs,
        _dir: dir,
    }
}

fn ids(tvdb_id: Option<u64>, tmdb_id: Option<u64>, imdb_id: Option<&str>) -> ExternalIds {
    ExternalIds {
        tmdb_id,
        imdb_id: imdb_id.map(str::to_owned),
        tvdb_id,
    }
}

#[tokio::test]
async fn friends_is_found_by_any_of_its_ids_with_236_episodes() {
    let running = skyhook().await;
    for asked in [
        ids(Some(79168), None, None),
        ids(None, Some(1668), None),
        ids(None, None, Some("tt0108778")),
    ] {
        let friends = running.skyhook.lookup(Kind::Show, &asked).await.unwrap();
        let aired = friends.parts.iter().filter(|p| p.season != Some(0)).count();
        assert_eq!(aired, 236, "{asked:?}");
        assert_eq!(friends.ids, ids(Some(79168), Some(1668), Some("tt0108778")));
    }
}

#[tokio::test]
async fn a_search_answers_from_the_catalogue_then_the_recordings() {
    let running = skyhook().await;
    let query = |name: &str, year| TitleQuery {
        kind: Kind::Show,
        name: name.into(),
        year,
    };
    let breaking = running
        .skyhook
        .search(&query("Breaking Bad", None))
        .await
        .unwrap();
    assert_eq!(breaking[0].ids.tvdb_id, Some(81189), "the catalogue's");
    let fringe = running
        .skyhook
        .search(&query("Fringe", Some(2008)))
        .await
        .unwrap();
    assert_eq!(fringe.len(), 1, "the year narrows: {fringe:?}");
    assert_eq!(fringe[0].ids.tvdb_id, Some(82066));
    let breaking = running
        .skyhook
        .lookup(Kind::Show, &ids(Some(81189), None, None))
        .await
        .unwrap();
    assert_eq!(breaking.parts.len(), 62, "the catalogue's seasons");
    assert!(breaking.poster.is_some());
}

#[tokio::test]
async fn a_film_or_an_unknown_show_is_said_plainly() {
    let running = skyhook().await;
    let film = running
        .skyhook
        .lookup(Kind::Film, &ids(None, Some(438631), None))
        .await
        .unwrap_err();
    assert_eq!(film.kind, ErrorKind::InvalidInput);
    let unknown = running
        .skyhook
        .lookup(Kind::Show, &ids(Some(999_999_999), None, None))
        .await
        .unwrap_err();
    assert_eq!(unknown.kind, ErrorKind::NotFound, "{unknown}");
}
