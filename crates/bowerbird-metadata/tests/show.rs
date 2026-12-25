//! Bowerbird's TheTVDB client against the made-up TheTVDB in `tests/fixtures/tvdb`.
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::http::StatusCode;
use bowerbird_core::plugin::{
    EpisodeOrder, EpisodeOrderName, MetadataSource, ShowStatus, TitleQuery,
};
use bowerbird_core::{ErrorKind, ExternalIds, Kind};
use bowerbird_http::HttpClient;
use bowerbird_http::cache::Caches;
use bowerbird_http::testing::{Answer, replay};
use bowerbird_metadata::tvdb::testing::{self, KEY};
use bowerbird_metadata::tvdb::{Tvdb, TvdbSettings};

struct Running {
    tvdb: Tvdb,
    _dirs: (tempfile::TempDir, tempfile::TempDir, tempfile::TempDir),
}

/// TheTVDB at `url`, signing in with `key`.
fn tvdb_at(url: &str, key: &str) -> Running {
    let (secrets_dir, secrets) = bowerbird_secrets::testing::secrets_with(&[("tvdb.api_key", key)]);
    let settings = TvdbSettings {
        api_key: Some("tvdb.api_key".parse().unwrap()),
        ..TvdbSettings::default()
    };
    let (settings_dir, _, live) = bowerbird_settings::testing::started(&settings);
    let cache = tempfile::tempdir().unwrap();
    let caches = Caches::new(cache.path().to_path_buf());
    let tvdb = Tvdb::new(live, url, HttpClient::new().unwrap(), &caches, secrets).unwrap();
    Running {
        tvdb,
        _dirs: (secrets_dir, settings_dir, cache),
    }
}

async fn tvdb(key: &str) -> Running {
    tvdb_at(&testing::serve().await, key)
}

fn by_tvdb_id(id: u64) -> ExternalIds {
    ExternalIds {
        tvdb_id: Some(id),
        ..ExternalIds::default()
    }
}

fn harbor_lights() -> TitleQuery {
    TitleQuery {
        kind: Kind::Show,
        name: "Harbor Lights".into(),
        year: None,
    }
}

#[tokio::test]
async fn a_show_is_found_by_its_english_name_with_its_ids() {
    let running = tvdb(KEY).await;
    let found = running.tvdb.search(&harbor_lights()).await.unwrap();
    let names: Vec<(&str, Option<u16>)> = found
        .iter()
        .map(|show| (show.name.as_str(), show.year))
        .collect();
    assert_eq!(
        names,
        [("Harbor Lights", Some(2019)), ("Harbor Lights", Some(1987))]
    );
    let first = &found[0];
    assert_eq!(
        first.ids,
        ExternalIds {
            tvdb_id: Some(900001),
            tmdb_id: Some(700001),
            imdb_id: Some("tt9000001".into()),
        }
    );
    assert_eq!(first.original_name.as_deref(), Some("Kikō no Akari"));
    assert_eq!(
        first.aliases,
        ["Kikō no Akari", "Harbour Lights"],
        "Latin only"
    );
    // A Search row: the rest is the show's lookup.
    assert_eq!(first.overview, None);
    assert_eq!(first.facts.original_language, None);
    assert_eq!(first.facts.show_type, None);
    assert!(first.parts.is_empty(), "a search lists no episodes");
    assert_eq!(first.facts.votes, None);
    assert_eq!(first.facts.name_languages, Some(2));
    assert_eq!(found[1].ids, by_tvdb_id(900002), "no outside ids");
    assert_eq!(found[1].facts.name_languages, None, "`null` translations");

    let unknown = TitleQuery {
        name: "Copper Hollow".into(),
        ..harbor_lights()
    };
    assert!(running.tvdb.search(&unknown).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_show_lists_every_aired_episode_with_its_tvdb_id() {
    let running = tvdb(KEY).await;
    let show = running
        .tvdb
        .lookup(Kind::Show, &by_tvdb_id(900001))
        .await
        .unwrap();
    assert_eq!(show.name, "Harbor Lights", "not the English alias after it");
    assert_eq!(show.year, Some(2019));
    assert_eq!(show.status, Some(ShowStatus::Continuing));
    assert_eq!(show.facts.studios, ["Made-Up Network"]);
    assert_eq!(
        show.facts.name_languages,
        Some(2),
        "an alias adds no language"
    );
    assert!(
        show.aliases
            .contains(&"Harbor Lights: The Keeper".to_owned())
    );
    let parts: Vec<(Option<u32>, Option<u32>, Option<u64>)> = show
        .parts
        .iter()
        .map(|part| (part.season, part.number, part.tvdb_id))
        .collect();
    assert_eq!(
        parts,
        [
            (Some(0), Some(1), Some(9100001)),
            (Some(1), Some(1), Some(9100011)),
            (Some(1), Some(2), Some(9100012)),
            (Some(1), Some(3), Some(9100013)),
            (Some(2), Some(1), Some(9100021)),
            (Some(2), Some(2), Some(9100022)),
        ],
        "both pages, the special first"
    );
    let pilot = &show.parts[1];
    assert_eq!(pilot.name.as_deref(), Some("First Light"));
    assert_eq!(pilot.release_dates.air.as_deref(), Some("2019-04-07"));
    assert_eq!(pilot.absolute, Some(1));
    assert_eq!(show.parts[3].name, None, "TBA is no name");
    assert_eq!(show.parts[5].running_minutes, Some(24), "the show's");

    let by_tmdb = ExternalIds {
        tmdb_id: Some(700001),
        ..ExternalIds::default()
    };
    let by_imdb = ExternalIds {
        imdb_id: Some("tt9000001".into()),
        ..ExternalIds::default()
    };
    for ids in [by_tmdb, by_imdb] {
        let again = running.tvdb.lookup(Kind::Show, &ids).await.unwrap();
        assert_eq!(again.ids.tvdb_id, Some(900001), "{ids:?}");
    }
    let missing = running
        .tvdb
        .lookup(Kind::Show, &by_tvdb_id(999999))
        .await
        .unwrap_err();
    assert_eq!(missing.kind, ErrorKind::NotFound);
}

#[tokio::test]
async fn a_show_keeps_the_orders_it_has_by_episode_id() {
    let running = tvdb(KEY).await;
    let show = running
        .tvdb
        .lookup(Kind::Show, &by_tvdb_id(900001))
        .await
        .unwrap();
    let names: Vec<EpisodeOrderName> = show.orders.iter().map(|order| order.order).collect();
    assert_eq!(
        names,
        [EpisodeOrderName::Alternate, EpisodeOrderName::Dvd],
        "the ones its seasons name; an unknown one and one with no episodes left out"
    );
    let alternate: &EpisodeOrder = &show.orders[0];
    let third = show.parts[3].tvdb_id.unwrap();
    let placed = alternate
        .episodes
        .iter()
        .find(|episode| episode.tvdb_id == third)
        .unwrap();
    assert_eq!((placed.season, placed.number), (2, 1), "aired S01E03");
}

/// The first page names a second one, which TheTVDB does not have.
#[tokio::test]
async fn a_missing_page_of_episodes_keeps_the_pages_before_it() {
    let url = replay(testing::fixtures(), |call| {
        if call.query.get("page").is_some_and(|page| page == "1") {
            return Answer::Recorded("not_found.json".into(), StatusCode::NOT_FOUND);
        }
        testing::answer(call)
    })
    .await
    .unwrap();
    let whole = tvdb(KEY).await;
    let short = tvdb_at(&url, KEY);
    let ids = by_tvdb_id(900001);
    let whole = whole.tvdb.lookup(Kind::Show, &ids).await.unwrap();
    let short = short.tvdb.lookup(Kind::Show, &ids).await.unwrap();
    assert!(!short.parts.is_empty());
    assert!(short.parts.len() < whole.parts.len());
}

#[tokio::test]
async fn a_wrong_key_is_refused_and_named_without_the_key() {
    let running = tvdb("made-up-wrong-key").await;
    let refused = running.tvdb.search(&harbor_lights()).await.unwrap_err();
    assert_eq!(refused.kind, ErrorKind::Forbidden);
    assert!(refused.message.contains("TheTVDB refused"), "{refused:?}");
    let all = format!("{refused:?}");
    assert!(!all.contains("made-up-wrong-key"), "{all}");
}

/// A token lasts a month: once TheTVDB refuses it, the client signs in again and asks once
/// more.
#[tokio::test]
async fn a_refused_token_signs_in_again() {
    let sign_ins = Arc::new(AtomicUsize::new(0));
    let refused_once = Arc::new(AtomicUsize::new(0));
    let (counted, refused) = (Arc::clone(&sign_ins), Arc::clone(&refused_once));
    let url = replay(testing::fixtures(), move |call| {
        if call.path == "/login" {
            counted.fetch_add(1, Ordering::SeqCst);
        } else if refused.fetch_add(1, Ordering::SeqCst) == 0 {
            return Answer::Recorded("unauthorized.json".into(), StatusCode::UNAUTHORIZED);
        }
        testing::answer(call)
    })
    .await
    .unwrap();
    let running = tvdb_at(&url, KEY);
    let found = running.tvdb.search(&harbor_lights()).await.unwrap();
    assert_eq!(found.len(), 2);
    assert_eq!(sign_ins.load(Ordering::SeqCst), 2);
    running
        .tvdb
        .search(&TitleQuery {
            name: "Copper Hollow".into(),
            ..harbor_lights()
        })
        .await
        .unwrap();
    assert_eq!(sign_ins.load(Ordering::SeqCst), 2, "the token is kept");
}
