//! Records the TMDB Fixtures `recorded.rs` replays, from the real service: off by default,
//! run by hand. Bowerbird's own TMDB client makes every call, under its own rate limit,
//! through a local proxy that writes each answer.
//!
//! Run from the repo root with the secrets only in the environment: never printed, put in
//! arguments or written down. For example:
//!
//! ```text
//! TMDB_TOKEN=... cargo test -p bowerbird-tmdb --test record record -- --ignored --exact --nocapture
//! withsecret.sh -e TMDB_TOKEN tmdb-api read-access-token -e TMDB_API_KEY tmdb-api api-key -- cargo test -p bowerbird-tmdb --test record no_secret_in_the_fixtures -- --ignored --exact --nocapture
//! ```
//!
//! The first rewrites every Fixture it records; Fixtures from calls dropped from `CALLS`
//! stay until removed by hand. The second fails if either secret is in a Fixture and prints
//! only a count. Tests that compare dates against "today" take the recording day,
//! `RECORDED` in `recorded.rs`: bump it when recording again.
#![allow(
    clippy::disallowed_methods,
    reason = "writes only into its own scratch folder; the move into the Fixtures goes through confined"
)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "a hand-run tool; a failure should be loud"
)]

mod replay;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use axum::Router;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use bowerbird_cache::{CacheSettings, Caches};
use bowerbird_core::plugin::{MetadataSource, TitleQuery};
use bowerbird_core::{ExternalIds, Kind};
use bowerbird_http::{HttpClient, HttpSettings};
use bowerbird_tmdb::{Tmdb, TmdbSettings};
use serde_json::Value;

const TMDB: &str = "https://api.themoviedb.org";

/// What to ask, each chosen for a shape the hand-written Fixtures never had.
enum Call {
    Search(Kind, &'static str, Option<u16>),
    Lookup(Kind, u64),
    FindImdb(Kind, &'static str),
    FindTvdb(Kind, u64),
}

const CALLS: &[Call] = &[
    // 38 seasons and specials, still airing: two season requests, dates ahead.
    Call::Search(Kind::Show, "The Simpsons", None),
    Call::Lookup(Kind::Show, 456),
    // Three series and a special in season 0.
    Call::Search(Kind::Show, "Sherlock", None),
    Call::Lookup(Kind::Show, 19885),
    // Anime, numbered by season on TMDB; its original name is Japanese.
    Call::Search(Kind::Anime, "Attack on Titan", None),
    Call::Lookup(Kind::Anime, 1429),
    // Daily, numbered by season like any show; a short one, as most run to thousands.
    Call::Search(Kind::DailyShow, "The Opposition with Jordan Klepper", None),
    Call::Lookup(Kind::DailyShow, 973606),
    // What series.rs had by hand.
    Call::Search(Kind::Show, "Severance", None),
    Call::Lookup(Kind::Show, 95396),
    // A miniseries, ended.
    Call::Search(Kind::Show, "Chernobyl", None),
    Call::Lookup(Kind::Show, 987108),
    // A name several shows share, told apart by year.
    Call::Search(Kind::Show, "The Office", None),
    Call::Search(Kind::Show, "The Office", Some(2005)),
    Call::Lookup(Kind::Show, 2316),
    // Asked by its Spanish original name.
    Call::Search(Kind::Show, "La casa de papel", None),
    Call::Lookup(Kind::Show, 71446),
    // No TVDB or IMDb id.
    Call::Lookup(Kind::Show, 249_145),
    // Breaking Bad by its TVDB id.
    Call::FindTvdb(Kind::Show, 81189),
    // Films: a remake sharing its name, an accent, an ampersand.
    Call::Search(Kind::Film, "The Lion King", None),
    Call::Search(Kind::Film, "The Lion King", Some(2019)),
    Call::Lookup(Kind::Film, 420_818),
    Call::Search(Kind::Film, "Amelie", None),
    Call::Search(Kind::Film, "Amelie", Some(2001)),
    Call::FindImdb(Kind::Film, "tt99021191"),
    Call::Search(Kind::Film, "Fast & Furious", Some(2009)),
    Call::Lookup(Kind::Film, 13804),
];

fn fixtures() -> PathBuf {
    replay::recorded()
}

#[tokio::test]
#[ignore = "calls the real TMDB; see this file's module doc"]
async fn record() {
    let token = std::env::var("TMDB_TOKEN").expect("TMDB_TOKEN: the v4 read access token");
    assert!(!token.is_empty(), "TMDB_TOKEN is empty");
    let (_secrets_dir, secrets) =
        bowerbird_secrets::testing::secrets_with(&[("tmdb.api_key", &token)]);
    let scratch = tempfile::tempdir().unwrap();
    let written = scratch.path().join("written");
    std::fs::create_dir_all(&written).unwrap();
    let proxy = Arc::new(Proxy {
        // Not `HttpClient`: the Tmdb client in front already applies Bowerbird's limits.
        http: reqwest::Client::new(),
        written: written.clone(),
    });
    let app = Router::new().fallback(forward).with_state(proxy);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/3", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await });

    let settings = TmdbSettings {
        api_key: Some(bowerbird_secrets::SecretName::try_new("tmdb.api_key").unwrap()),
        url,
        ..TmdbSettings::default()
    };
    let caches = Caches::new(CacheSettings {
        dir: scratch.path().join("cache"),
        ..CacheSettings::default()
    });
    let http = HttpClient::new(&HttpSettings::default()).unwrap();
    let tmdb = Tmdb::new(settings, http, &caches, secrets.clone()).unwrap();
    let mut failed = 0;
    for call in CALLS {
        let asked = match call {
            Call::Search(kind, name, year) => {
                let query = TitleQuery {
                    kind: *kind,
                    name: (*name).to_owned(),
                    year: *year,
                };
                tmdb.search(&query).await.map(|_| ())
            }
            Call::Lookup(kind, tmdb_id) => tmdb
                .lookup(
                    *kind,
                    &ExternalIds {
                        tmdb_id: Some(*tmdb_id),
                        ..ExternalIds::default()
                    },
                )
                .await
                .map(|_| ()),
            Call::FindImdb(kind, imdb_id) => tmdb
                .lookup(
                    *kind,
                    &ExternalIds {
                        imdb_id: Some((*imdb_id).to_owned()),
                        ..ExternalIds::default()
                    },
                )
                .await
                .map(|_| ()),
            Call::FindTvdb(kind, tvdb_id) => tmdb
                .lookup(
                    *kind,
                    &ExternalIds {
                        tvdb_id: Some(*tvdb_id),
                        ..ExternalIds::default()
                    },
                )
                .await
                .map(|_| ()),
        };
        if let Err(error) = asked {
            eprintln!("failed: {}", error.message);
            failed += 1;
        }
    }
    assert_eq!(failed, 0, "calls failed; no Fixture was replaced");

    let target = fixtures();
    std::fs::create_dir_all(&target).unwrap();
    let mut total = 0;
    for entry in std::fs::read_dir(&written).unwrap() {
        let entry = entry.unwrap();
        // Through a file of its own beside the Fixture, so a Fixture is only ever replaced
        // whole and only inside its folder.
        let staged = target.join(format!(".{}.recording", entry.file_name().display()));
        std::fs::write(&staged, std::fs::read(entry.path()).unwrap()).unwrap();
        bowerbird_core::confined::rename(&target, &staged, &target.join(entry.file_name()))
            .unwrap();
        total += entry.metadata().unwrap().len();
    }
    eprintln!("recorded {total} bytes into {}", target.display());
}

/// Run under `withsecret.sh` with both secrets in the environment: fails if either is in a
/// Fixture, and says only how many files hold one.
#[test]
#[ignore = "needs the TMDB secrets; see this file's module doc"]
fn no_secret_in_the_fixtures() {
    let secrets: Vec<String> = ["TMDB_TOKEN", "TMDB_API_KEY"]
        .iter()
        .map(|name| std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set")))
        .collect();
    for (name, secret) in ["TMDB_TOKEN", "TMDB_API_KEY"].iter().zip(&secrets) {
        assert!(secret.len() >= 16, "{name} is too short to look for");
    }
    let mut checked = 0;
    let mut holding = 0;
    for dir in [fixtures(), fixtures().join("..")] {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if !path.is_file() {
                continue;
            }
            checked += 1;
            let body = String::from_utf8_lossy(&std::fs::read(&path).unwrap()).into_owned();
            if secrets.iter().any(|secret| body.contains(secret.as_str())) {
                holding += 1;
            }
        }
    }
    eprintln!("{holding} of {checked} Fixture files hold a secret");
    assert_eq!(holding, 0, "a Fixture holds a secret");
}

struct Proxy {
    http: reqwest::Client,
    written: PathBuf,
}

/// Passes the call to TMDB with its Authorization header, writes the trimmed answer under
/// its Fixture name, and answers with what it wrote.
async fn forward(
    State(proxy): State<Arc<Proxy>>,
    uri: Uri,
    headers: HeaderMap,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    // A v3 key would ride in the query, where a logged URL could carry it.
    assert!(
        !params.contains_key("api_key"),
        "record with the read access token"
    );
    let name = replay::fixture_name(uri.path(), &params).expect("a call the client makes");
    let mut request = proxy.http.get(format!("{TMDB}{uri}"));
    if let Some(auth) = headers.get(header::AUTHORIZATION) {
        request = request.header(header::AUTHORIZATION, auth);
    }
    let response = request.send().await.unwrap();
    let status = response.status();
    let body: Value = response.json().await.unwrap_or(Value::Null);
    if status != StatusCode::OK {
        eprintln!("{name}: TMDB answered {status}");
        return (status, axum::Json(body)).into_response();
    }
    let body = trim(body);
    let bytes = serde_json::to_vec(&body).unwrap();
    tokio::fs::write(proxy.written.join(&name), &bytes)
        .await
        .unwrap();
    eprintln!("{name}: {} bytes", bytes.len());
    axum::Json(body).into_response()
}

/// Fields the client never reads and that make up most of the bytes.
const BULKY: &[&str] = &[
    "crew",
    "guest_stars",
    "still_path",
    "backdrop_path",
    "logo_path",
    "profile_path",
    "vote_average",
    "vote_count",
    "popularity",
    "production_code",
    "created_by",
    "spoken_languages",
    "last_episode_to_air",
    "next_episode_to_air",
    "homepage",
    "tagline",
    "belongs_to_collection",
    "genre_ids",
    "show_id",
    "_id",
];

/// Drops [`BULKY`] everywhere, and the overview of a season or episode, which the client
/// never reads (a Title's own overview stays).
fn trim(value: Value) -> Value {
    match value {
        Value::Array(items) => Value::Array(items.into_iter().map(trim).collect()),
        Value::Object(map) => {
            let numbered = map.contains_key("season_number");
            Value::Object(
                map.into_iter()
                    .filter(|(key, _)| !BULKY.contains(&key.as_str()))
                    .filter(|(key, _)| !(numbered && key == "overview"))
                    .map(|(key, value)| (key, trim(value)))
                    .collect(),
            )
        }
        other => other,
    }
}
