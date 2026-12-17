//! Every TMDB and TheTVDB fixture read two ways: straight to `TitleMetadata`, as the own-keys
//! path reads it, and through the relay's bytes, as a relay client will. Both must agree.
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use bowerbird_core::plugin::{
    EpisodeOrder, EpisodeOrderName, OrderedEpisode, PartMetadata, Rating, ReleaseDates, ShowStatus,
    ShowType, TitleFacts, TitleMetadata,
};
use bowerbird_core::{ExternalIds, Kind};
use bowerbird_upstream::relay::{self, FormatError, proto};
use bowerbird_upstream::{tmdb, tvdb};
use prost::Message as _;
use serde::de::DeserializeOwned;

fn read<T: DeserializeOwned>(path: &Path) -> T {
    let bytes = fs::read(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    serde_json::from_slice(&bytes).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn fixtures(source: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../bowerbird-{source}/tests/fixtures"))
}

fn json_files(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap_or_else(|error| panic!("{}: {error}", dir.display()))
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .collect();
    files.sort();
    files
}

fn file_name(path: &Path) -> &str {
    path.file_name().and_then(|name| name.to_str()).unwrap()
}

fn same_through_the_relay(title: &TitleMetadata, from: &str) {
    let relayed = relay::decode(&relay::encode(title)).unwrap();
    assert_eq!(&relayed, title, "{from}");
}

fn same_search_through_the_relay(found: &[TitleMetadata], from: &str) {
    let relayed = relay::decode_search(&relay::encode_search(found)).unwrap();
    assert_eq!(relayed, found, "{from}");
}

/// Each TMDB answer as the client reads it: a show is its record plus the seasons appended in
/// its `_seasons_` files.
fn tmdb_titles(dir: &Path) -> usize {
    let mut read_count = 0;
    let files = json_files(dir);
    for path in &files {
        let name = file_name(path);
        if name.starts_with("movie_") {
            same_through_the_relay(&read::<tmdb::Movie>(path).into_metadata(), name);
        } else if name.starts_with("search_movie_") {
            let found: tmdb::SearchResponse<tmdb::SearchResult> = read(path);
            let found: Vec<TitleMetadata> = found
                .results
                .into_iter()
                .map(tmdb::SearchResult::into_metadata)
                .collect();
            same_search_through_the_relay(&found, name);
        } else if name.starts_with("search_tv_") {
            let found: tmdb::SearchResponse<tmdb::ShowResult> = read(path);
            let found: Vec<TitleMetadata> = found
                .results
                .into_iter()
                .map(|show| show.into_metadata(Kind::Show))
                .collect();
            same_search_through_the_relay(&found, name);
        } else if name.starts_with("find_") {
            let found: tmdb::FindResponse = read(path);
            let films = found
                .movie_results
                .into_iter()
                .map(|film| film.into_metadata());
            let shows = (found.tv_results.into_iter()).map(|show| show.into_metadata(Kind::Show));
            let found: Vec<TitleMetadata> = films.chain(shows).collect();
            same_search_through_the_relay(&found, name);
        } else if name.starts_with("tv_") && !name.contains("_seasons_") {
            let show: tmdb::Show = read(path);
            let stem = name.trim_end_matches(".json");
            let mut appended: HashMap<String, serde_json::Value> = HashMap::new();
            for seasons in files
                .iter()
                .filter(|other| file_name(other).starts_with(&format!("{stem}_seasons_")))
            {
                appended.extend(read::<HashMap<String, serde_json::Value>>(seasons));
            }
            let seasons: Vec<tmdb::Season> = (show.seasons.iter())
                .filter_map(|season| appended.remove(&format!("season/{}", season.season_number)))
                .map(|season| serde_json::from_value(season).unwrap())
                .collect();
            let title = show.into_metadata(Kind::Show, seasons);
            assert!(!title.parts.is_empty(), "{name}: a show with episodes");
            same_through_the_relay(&title, name);
        } else if name.starts_with("tv_") {
            continue;
        } else {
            panic!("{name}: a fixture this test does not read");
        }
        read_count += 1;
    }
    read_count
}

#[test]
fn tmdb_films_shows_and_searches_read_the_same_through_the_relay() {
    let read = tmdb_titles(&fixtures("tmdb")) + tmdb_titles(&fixtures("tmdb").join("recorded"));
    assert!(read >= 30, "the fixtures were found: {read}");
}

#[test]
fn tvdb_shows_with_several_orders_and_searches_read_the_same_through_the_relay() {
    let dir = fixtures("tvdb");
    let mut searches = 0;
    for path in json_files(&dir) {
        let name = file_name(&path);
        if !name.starts_with("search_") {
            continue;
        }
        let found: tvdb::Answer<Vec<tvdb::SearchResult>> = read(&path);
        let found: Vec<TitleMetadata> = (found.data.into_iter())
            .filter_map(|show| show.into_metadata(Kind::Show))
            .collect();
        same_search_through_the_relay(&found, name);
        searches += 1;
    }
    assert_eq!(searches, 2, "both searches read");

    let series: tvdb::Answer<tvdb::Series> = read(&dir.join("series_900001_extended.json"));
    let series = series.data;
    let page = |order: &str, page: u32| -> Option<Vec<tvdb::Episode>> {
        let path = dir.join(format!("series_900001_episodes_{order}_page_{page}.json"));
        path.exists()
            .then(|| read::<tvdb::Answer<tvdb::EpisodePage>>(&path).data.episodes)
    };
    let aired: Vec<tvdb::Episode> = (0..)
        .map_while(|n| page("official_eng", n))
        .flatten()
        .collect();
    let orders: Vec<(EpisodeOrderName, Vec<tvdb::Episode>)> = (series.orders().into_iter())
        .map(|order| {
            let episodes = page(tvdb::season_type(order), 0).unwrap_or_default();
            (order, episodes)
        })
        .collect();
    let show = series.into_metadata(Kind::Show, aired, orders);
    assert!(show.orders.len() >= 2, "several orders: {:?}", show.orders);
    same_through_the_relay(&show, "series_900001");
}

/// Literals without `..`: a field added to `TitleMetadata` stops this compiling until it is
/// set here, and then fails it until the relay format carries it.
fn every_field_set() -> TitleMetadata {
    let dates = ReleaseDates {
        cinema: Some("2031-04-02".to_owned()),
        digital: Some("2031-06-20".to_owned()),
        physical: Some("2031-07-15".to_owned()),
        air: Some("1969-12-31".to_owned()),
    };
    TitleMetadata {
        kind: Kind::Show,
        name: "Lantern Harbor".to_owned(),
        year: Some(2031),
        ids: ExternalIds {
            tmdb_id: Some(900_004),
            imdb_id: Some("tt9000004".to_owned()),
            tvdb_id: Some(900_005),
        },
        parts: vec![PartMetadata {
            season: Some(0),
            number: Some(1),
            name: Some("The Lamp Room".to_owned()),
            release_dates: dates,
            running_minutes: Some(44),
            absolute: Some(12),
            tvdb_id: Some(900_006),
        }],
        poster: Some("https://images.example/lantern.jpg".to_owned()),
        aliases: vec!["Harbor of Lanterns".to_owned()],
        original_name: Some("Le Port aux Lanternes".to_owned()),
        overview: Some("A keeper and a ledger.".to_owned()),
        status: Some(ShowStatus::Ended),
        facts: TitleFacts {
            genres: vec!["Drama".to_owned()],
            keywords: vec!["lighthouse".to_owned()],
            studios: vec!["Northlight".to_owned()],
            original_language: Some("fr".to_owned()),
            countries: vec!["FR".to_owned()],
            show_type: Some(ShowType::Miniseries),
            rating: Rating::from_tenths(78),
            votes: Some(1_234),
            name_languages: Some(7),
        },
        orders: vec![EpisodeOrder {
            order: EpisodeOrderName::AlternateDvd,
            episodes: vec![OrderedEpisode {
                tvdb_id: 900_006,
                season: 1,
                number: 0,
            }],
        }],
    }
}

#[test]
fn every_field_survives_the_relay() {
    same_through_the_relay(&every_field_set(), "every field set");
    let film = TitleMetadata {
        kind: Kind::Film,
        ..every_field_set()
    };
    same_through_the_relay(&film, "a film");
}

#[test]
fn a_missing_value_stays_apart_from_an_empty_one() {
    let mut title = every_field_set();
    title.year = None;
    title.poster = Some(String::new());
    title.overview = None;
    title.parts = vec![
        PartMetadata {
            season: Some(0),
            number: Some(0),
            name: Some(String::new()),
            ..PartMetadata::default()
        },
        PartMetadata::default(),
    ];
    title.facts = TitleFacts {
        rating: Rating::from_tenths(0),
        votes: Some(0),
        ..TitleFacts::default()
    };
    title.status = None;
    same_through_the_relay(&title, "zeros and empties against no value");
}

#[test]
fn an_older_client_reads_a_newer_relays_answer() {
    let title = every_field_set();
    let mut newer = proto::Title::from(&title);
    if let Some(facts) = newer.facts.as_mut() {
        facts.show_type = 99;
    }
    newer.orders.push(proto::Order {
        name: 99,
        tvdb_ids: vec![1],
        seasons: vec![1],
        numbers: vec![1],
    });
    let mut bytes = newer.encode_to_vec();
    // Field 99, a varint 1: a field this client was built before.
    bytes.extend([0x98, 0x06, 0x01]);
    let read = relay::decode(&bytes).unwrap();
    let expected = TitleMetadata {
        facts: TitleFacts {
            show_type: None,
            ..title.facts.clone()
        },
        ..title
    };
    assert_eq!(
        read, expected,
        "unknown field, enum value and order skipped"
    );
}

#[test]
fn an_answer_that_is_not_a_title_is_refused() {
    let no_kind = proto::Title {
        name: "Nameless".to_owned(),
        ..proto::Title::default()
    };
    let refused = relay::decode(&no_kind.encode_to_vec());
    assert!(matches!(refused, Err(FormatError::NoKind)), "{refused:?}");
    let mut uneven = proto::Title::from(&every_field_set());
    uneven.orders[0].numbers.push(2);
    let refused = relay::decode(&uneven.encode_to_vec());
    assert!(
        matches!(refused, Err(FormatError::UnevenOrder)),
        "{refused:?}"
    );
    let refused = relay::decode(br#"{"error":"too old"}"#);
    assert!(
        matches!(refused, Err(FormatError::Decode(_))),
        "{refused:?}"
    );
}
