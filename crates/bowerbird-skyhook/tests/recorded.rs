//! Bowerbird's Skyhook client over answers recorded from the real Skyhook.
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]

use bowerbird_cache::Caches;
use bowerbird_core::plugin::{MetadataSource, TitleQuery};
use bowerbird_core::{ErrorKind, ExternalIds, Kind};
use bowerbird_http::HttpClient;
use bowerbird_skyhook::{Skyhook, SkyhookSettings};

struct Running {
    skyhook: Skyhook,
    _dir: tempfile::TempDir,
}

async fn skyhook() -> Running {
    let dir = tempfile::tempdir().unwrap();
    let caches = Caches::new(dir.path().join("cache"));
    let http = HttpClient::new().unwrap();
    let settings = SkyhookSettings {
        url: bowerbird_skyhook::testing::serve().await,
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
async fn an_unknown_show_is_not_found() {
    let running = skyhook().await;
    let unknown = running
        .skyhook
        .lookup(Kind::Show, &ids(Some(999_999_999), None, None))
        .await
        .unwrap_err();
    assert_eq!(unknown.kind, ErrorKind::NotFound, "{unknown}");
}

/// #2217: Skyhook reads no slug. One search by its words finds the show whose slug it is,
/// the second answer here; a near name, the first answer, is never taken for it.
#[tokio::test]
async fn a_slug_is_read_by_one_search_kept_only_on_an_exact_match() {
    use bowerbird_http::testing::{Answer, replay};
    use std::sync::{Arc, Mutex};

    let terms = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&terms);
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/recorded");
    // Every search answers Friends' recorded list, whatever its term.
    let url = replay(dir, move |call| {
        let term = call.query.get("term").cloned().unwrap_or_default();
        seen.lock().unwrap().push(term);
        Answer::Recorded("search_friends.json".into(), axum::http::StatusCode::OK)
    })
    .await
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let settings = SkyhookSettings {
        url,
        ..SkyhookSettings::default()
    };
    let skyhook = Skyhook::new(
        settings,
        HttpClient::new().unwrap(),
        &Caches::new(dir.path().join("cache")),
    )
    .unwrap();

    assert_eq!(
        skyhook.tvdb_id_by_slug("friends-2021").await.unwrap(),
        396947
    );
    assert_eq!(*terms.lock().unwrap(), ["friends 2021"], "one search");
    let near = skyhook.tvdb_id_by_slug("friends-1999").await.unwrap_err();
    assert_eq!(near.kind, ErrorKind::NotFound, "{near}");
}
