//! A show as TMDB lists it, from a stand-in TMDB, compared with the shared mapping run on the
//! same answers.

#![allow(clippy::unwrap_used, reason = "a failure should be loud")]

use crate::common;

use bowerbird_metadata_api::metadata_types::metadata::TitleMetadata;
use bowerbird_metadata_api::metadata_types::title::Kind;
use bowerbird_metadata_api::relay::decode;
use bowerbird_metadata_api::tmdb::{Season, Show};
use common::{Options, Setup, StandIn, clock};
use serde_json::{Value, json};

const RECORD: &str =
    "/3/tv/91001?append_to_response=external_ids%2Calternative_titles%2Ckeywords%2Ctranslations";

fn record() -> Value {
    let seasons: Vec<Value> = (0..22).map(|n| json!({"season_number": n})).collect();
    json!({"id": 91001, "name": "Harbor Lights", "first_air_date": "2019-03-04",
        "seasons": seasons, "external_ids": {"tvdb_id": 81001}})
}

fn season(n: u32) -> Value {
    json!({"episodes": [{"season_number": n, "episode_number": 1, "name": format!("Night {n}"),
        "air_date": "2019-03-04"}]})
}

/// The target of one call for `numbers`' seasons.
fn seasons_target(numbers: std::ops::Range<u32>) -> String {
    let keys: Vec<String> = numbers.map(|n| format!("season%2F{n}")).collect();
    format!("/3/tv/91001?append_to_response={}", keys.join("%2C"))
}

/// 22 seasons, two calls' worth; TMDB lists season 5 and does not serve it.
async fn listed(tmdb: &StandIn) {
    let route = async |target: &str, body: Value| {
        tmdb.body_route(target, body.to_string().into_bytes()).await;
    };
    route(RECORD, record()).await;
    for numbers in [0..20, 20..22] {
        let target = seasons_target(numbers.clone());
        let mut body = json!({"id": 91001});
        for n in numbers.filter(|n| *n != 5) {
            body[format!("season/{n}")] = season(n);
        }
        route(&target, body).await;
    }
}

fn expected() -> TitleMetadata {
    let show: Show = serde_json::from_value(record()).unwrap();
    let seasons: Vec<Season> = (0..22)
        .filter(|n| *n != 5)
        .map(|n| serde_json::from_value(season(n)).unwrap())
        .collect();
    show.into_metadata(Kind::Show, seasons)
}

#[tokio::test]
async fn a_show_as_tmdb_lists_it_holds_every_season_tmdb_serves() {
    let setup = Setup::new(Options::default()).await;
    listed(&setup.tmdb).await;
    let relay = setup.relay(clock()).await;

    let got = relay.get("/tmdb-show/tmdb/91001").await;
    let again = relay.get("/tmdb-show/tmdb/91001").await;

    assert_eq!(decode(&got.body).unwrap(), expected());
    assert_eq!(again.body, got.body);
    let targets: Vec<String> = setup.tmdb.seen().into_iter().map(|r| r.target).collect();
    let calls = [
        RECORD.to_owned(),
        seasons_target(0..20),
        seasons_target(20..22),
    ];
    assert_eq!(targets, calls, "20 seasons a call, then the cache");
}

#[tokio::test]
async fn a_show_tmdb_lists_is_found_by_its_imdb_or_tvdb_id() {
    let setup = Setup::new(Options::default()).await;
    listed(&setup.tmdb).await;
    for (find, id) in [
        ("tt0810010?external_source=imdb_id", 91001),
        ("81001?external_source=tvdb_id", 91001),
    ] {
        let found = json!({"tv_results": [{"id": id, "name": "Harbor Lights"}]});
        let target = format!("/3/find/{find}");
        let body = found.to_string().into_bytes();
        setup.tmdb.body_route(&target, body).await;
    }
    let none = json!({"movie_results": [{"id": 1, "title": "Harbor"}]});
    let body = none.to_string().into_bytes();
    setup.tmdb.body_route("/3/find/81002", body).await;
    let relay = setup.relay(clock()).await;

    let by_imdb = relay.get("/tmdb-show/imdb/tt0810010").await;
    let by_tvdb = relay.get("/tmdb-show/tvdb/81001").await;
    let a_film = relay.get("/tmdb-show/tvdb/81002").await;

    assert_eq!(decode(&by_imdb.body).unwrap(), expected());
    assert_eq!(by_tvdb.body, by_imdb.body);
    assert_eq!(a_film.status, 404, "a film is not a show");
    assert_eq!(setup.tmdb.calls(), 6, "three finds, one show");
}

#[tokio::test]
async fn a_season_that_does_not_read_is_an_upstream_error() {
    let setup = Setup::new(Options::default()).await;
    let show = json!({"id": 1, "name": "Harbor Lights", "seasons": [{"season_number": 1}],
        "season/1": {"episodes": 3}});
    let body = show.to_string().into_bytes();
    setup.tmdb.body_route("/3/tv/1", body).await;
    let relay = setup.relay(clock()).await;

    let got = relay.get("/tmdb-show/tmdb/1").await;

    assert_eq!(got.status, 502);
    assert_eq!(got.body, r#"{"error":"upstream_error"}"#);
}
