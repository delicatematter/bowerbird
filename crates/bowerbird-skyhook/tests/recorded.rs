//! Bowerbird's Skyhook client over answers recorded from the real Skyhook.
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]

mod replay;

use bowerbird_cache::{CacheSettings, Caches};
use bowerbird_core::plugin::{MetadataSource, TitleQuery};
use bowerbird_core::{ErrorKind, ExternalIds, Kind};
use bowerbird_http::{HttpClient, HttpSettings};
use bowerbird_skyhook::{Skyhook, SkyhookSettings};

struct Running {
    skyhook: Skyhook,
    _dir: tempfile::TempDir,
}

async fn skyhook() -> Running {
    let dir = tempfile::tempdir().unwrap();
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
        url: replay::serve().await,
        ..SkyhookSettings::default()
    };
    Running {
        skyhook: Skyhook::new(settings, http, &caches).unwrap(),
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
async fn a_year_narrows_a_search() {
    let running = skyhook().await;
    let query = |name: &str, year| TitleQuery {
        kind: Kind::Show,
        name: name.into(),
        year,
    };
    let fringe = running
        .skyhook
        .search(&query("Fringe", Some(2008)))
        .await
        .unwrap();
    assert_eq!(fringe.len(), 1, "the year narrows: {fringe:?}");
    assert_eq!(fringe[0].ids.tvdb_id, Some(82066));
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
