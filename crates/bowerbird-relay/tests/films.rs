//! The relay's own film answers, from a stand-in TMDB. Each served answer is decoded with the
//! client's decoder and compared with the shared mapping run on the same fixtures.

#![allow(clippy::unwrap_used, reason = "a failure should be loud")]

use crate::common;

use std::io::Read as _;

use bowerbird_upstream::metadata_types::metadata::TitleMetadata;
use bowerbird_upstream::relay::{decode, decode_search};
use bowerbird_upstream::tmdb::{Movie, SearchResponse, SearchResult};
use common::{Options, Setup, clock, fixture_bytes};

/// The host and size Bowerbird puts before a TMDB poster path.
const IMAGES: &str = "https://image.tmdb.org/t/p/w342";
const FILM: &str = "/3/movie/9200001";

async fn fixture<T: serde::de::DeserializeOwned>(name: &str) -> T {
    serde_json::from_slice(&fixture_bytes(name).await).unwrap()
}

fn with_poster_url(mut title: TitleMetadata) -> TitleMetadata {
    title.poster = title.poster.map(|path| format!("{IMAGES}{path}"));
    title
}

async fn expected_film() -> TitleMetadata {
    let film: Movie = fixture("tmdb-movie.json").await;
    with_poster_url(film.into_metadata())
}

fn gunzip(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    flate2::read::GzDecoder::new(bytes)
        .read_to_end(&mut out)
        .unwrap();
    out
}

#[tokio::test]
async fn a_film_by_tmdb_id_is_the_mapping_as_json() {
    let setup = Setup::new(Options::default()).await;
    setup.tmdb.route(FILM, 200, "tmdb-movie.json").await;
    let relay = setup.relay(clock()).await;

    let plain = relay.get("/film/tmdb/9200001").await;
    let zipped = relay.get_gzip("/film/tmdb/9200001").await;
    let seen = setup.tmdb.seen();

    assert_eq!(plain.status, 200);
    assert_eq!(
        decode(&plain.body).unwrap(),
        expected_film().await,
        "the mapping"
    );
    assert_eq!(plain.header("content-type"), Some("application/json"));
    assert_eq!(
        plain.header("cache-control"),
        Some("public, max-age=15552000, must-revalidate")
    );
    assert_eq!(zipped.header("content-encoding"), Some("gzip"));
    assert_eq!(gunzip(&zipped.body), plain.body, "the same bytes");
    assert_eq!(
        seen.iter().map(|r| r.target.as_str()).collect::<Vec<_>>(),
        [
            "/3/movie/9200001?append_to_response=release_dates,external_ids,alternative_titles,keywords,translations"
        ],
        "one call with every append, then the cache"
    );
    println!(
        "film: {} bytes gzip, {} plain",
        zipped.body.len(),
        plain.body.len()
    );
}

#[tokio::test]
async fn a_film_by_imdb_id_is_found_through_tmdb() {
    let setup = Setup::new(Options::default()).await;
    setup.tmdb.route(FILM, 200, "tmdb-movie.json").await;
    setup
        .tmdb
        .route("/3/find/tt0920001", 200, "tmdb-find.json")
        .await;
    let relay = setup.relay(clock()).await;

    let by_imdb = relay.get("/film/imdb/tt0920001").await;
    let again = relay.get("/film/imdb/tt0920001").await;
    let by_tmdb = relay.get("/film/tmdb/9200001").await;

    assert_eq!(decode(&by_imdb.body).unwrap(), expected_film().await);
    assert_eq!(
        (again.body.clone(), by_tmdb.body.clone()),
        (by_imdb.body.clone(), by_imdb.body)
    );
    assert_eq!(setup.tmdb.calls(), 2, "the find, the film; then the cache");
    assert!(
        setup
            .tmdb
            .seen()
            .iter()
            .any(|r| r.target == "/3/find/tt0920001?external_source=imdb_id"),
        "TMDB's find by IMDb id"
    );
}

#[tokio::test]
async fn a_film_search_is_the_mapping_as_json() {
    let setup = Setup::new(Options::default()).await;
    setup
        .tmdb
        .route("/3/search/movie", 200, "tmdb-search-movie.json")
        .await;
    let relay = setup.relay(clock()).await;

    let plain = relay
        .get("/search/film?q=Lighthouse%20Keeper&year=2018")
        .await;
    let zipped = relay
        .get_gzip("/search/film?year=2018&q=Lighthouse+Keeper")
        .await;

    let found: SearchResponse<SearchResult> = fixture("tmdb-search-movie.json").await;
    let expected: Vec<TitleMetadata> = found
        .results
        .into_iter()
        .map(|film| with_poster_url(film.into_metadata()))
        .collect();
    assert_eq!(
        decode_search(&plain.body).unwrap(),
        expected,
        "every result"
    );
    assert_eq!(gunzip(&zipped.body), plain.body, "one spelling, one entry");
    assert_eq!(
        setup
            .tmdb
            .seen()
            .iter()
            .map(|r| r.target.as_str())
            .collect::<Vec<_>>(),
        ["/3/search/movie?query=lighthouse%20keeper&year=2018"],
        "TMDB's own query, once"
    );
    println!(
        "film search: {} bytes gzip, {} plain",
        zipped.body.len(),
        plain.body.len()
    );
}

#[tokio::test]
async fn an_unknown_film_is_404_and_kept_briefly() {
    let setup = Setup::new(Options::default()).await;
    setup
        .tmdb
        .route("/3/find/tt0000009", 200, "tmdb-find-none.json")
        .await;
    let relay = setup.relay(clock()).await;

    let by_tmdb = relay.get("/film/tmdb/9").await;
    let by_imdb = relay.get("/film/imdb/tt0000009").await;
    relay.get("/film/tmdb/9").await;
    relay.get("/film/imdb/tt0000009").await;

    for got in [&by_tmdb, &by_imdb] {
        assert_eq!(got.status, 404);
        assert_eq!(got.body, r#"{"error":"not_found"}"#);
    }
    assert_eq!(setup.tmdb.calls(), 2, "kept");
}
