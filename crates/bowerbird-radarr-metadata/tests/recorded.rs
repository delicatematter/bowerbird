//! Bowerbird's client for Radarr's metadata service over answers recorded from the real
//! service (`tests/fixtures/recorded/README.md`).
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]

mod replay;

use bowerbird_cache::{CacheSettings, Caches};
use bowerbird_core::id::TitleId;
use bowerbird_core::plugin::{MetadataSource, TitleQuery};
use bowerbird_core::{ErrorKind, ExternalIds, Kind, Title};
use bowerbird_http::{HttpClient, HttpSettings};
use bowerbird_radarr_metadata::{RadarrMetadata, RadarrMetadataSettings};

struct Running {
    radarr: RadarrMetadata,
    _dir: tempfile::TempDir,
}

async fn radarr() -> Running {
    let url = replay::serve().await;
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
    let settings = RadarrMetadataSettings {
        url,
        ..RadarrMetadataSettings::default()
    };
    Running {
        radarr: RadarrMetadata::new(settings, http, &caches).unwrap(),
        _dir: dir,
    }
}

fn tmdb(id: u64) -> ExternalIds {
    ExternalIds {
        tmdb_id: Some(id),
        ..ExternalIds::default()
    }
}

/// A Library's films are matched by name: one request each, not a search and then the
/// same film again.
#[tokio::test]
async fn a_film_matched_by_name_costs_one_request() {
    let running = radarr().await;
    let title = Title {
        id: TitleId::generate(),
        kind: Kind::Film,
        name: "Dune".into(),
        year: Some(2021),
        ids: ExternalIds::default(),
        poster: None,
        aliases: Vec::new(),
        profile_id: None,
        never_upgrade: false,
        follow: false,
        removed: false,
        needs_pick: false,
        tags: Vec::new(),
        show_type: None,
    };
    let matched = bowerbird_metadata::find(&running.radarr, &title)
        .await
        .unwrap();
    assert_eq!(running.radarr.requests_sent(), 1);
    let looked_up = running
        .radarr
        .lookup(Kind::Film, &tmdb(438631))
        .await
        .unwrap();
    assert_eq!(matched, looked_up, "the search answered it whole");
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
async fn a_film_is_found_by_imdb_id_and_an_unknown_one_is_not_found() {
    let running = radarr().await;
    let imdb = ExternalIds {
        imdb_id: Some("tt1160419".into()),
        ..ExternalIds::default()
    };
    let dune = running.radarr.lookup(Kind::Film, &imdb).await.unwrap();
    assert_eq!(dune.ids.tmdb_id, Some(438631));
    assert_eq!(dune.parts[0].running_minutes, Some(155));
    let missing = running
        .radarr
        .lookup(Kind::Film, &tmdb(999_999_999))
        .await
        .unwrap_err();
    assert_eq!(missing.kind, ErrorKind::NotFound);
}
