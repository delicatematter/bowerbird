//! `/about` as the document every client fetches, and the version every request names.

#![allow(clippy::unwrap_used, reason = "a failure should be loud")]

mod common;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use bowerbird_cache::Caches;
use bowerbird_core::plugin::{MetadataSource as _, TitleQuery};
use bowerbird_core::{ErrorKind, ExternalIds, Kind};
use bowerbird_http::{Clock, HttpClient, MetadataClient, RelayAddress, RelayConfig};
use bowerbird_metadata::RelayFormat;
use bowerbird_upstream::relay::{OWN_FILM_PATHS, OWN_SHOW_PATHS};
use common::{Options, Setup, clock, send};
use serde_json::Value;

async fn about(relay: &common::TestRelay) -> (common::Got, Value) {
    let got = relay.get("/about").await;
    let document = serde_json::from_slice(&got.body).unwrap();
    (got, document)
}

fn as_agent(
    relay: &common::TestRelay,
    target: &str,
    agent: Option<&str>,
) -> reqwest::RequestBuilder {
    let mut builder = reqwest::Client::builder().no_gzip();
    if let Some(agent) = agent {
        builder = builder.user_agent(agent);
    }
    builder.build().unwrap().get(relay.url(target))
}

#[tokio::test]
async fn about_serves_the_pace_paths_minimum_version_and_how_long_to_keep_it() {
    let setup = Setup::new(Options::default()).await;
    let relay = setup.relay(clock()).await;

    let (got, document) = about(&relay).await;
    let tmdb = &document["upstreams"][0];
    let tvdb = &document["upstreams"][1];

    assert_eq!(
        got.header("cache-control"),
        Some("no-store"),
        "every fetch reaches the Worker that counts installs"
    );
    assert_eq!(
        document["pace"],
        serde_json::json!({ "per_second": 2.0, "burst": 20, "per_day": 50_000 }),
        "Bowerbird's own pace by default"
    );
    assert_eq!(document["min_version"], "1.0.0", "as configured");
    assert_eq!(document["keep_secs"], 3600, "the default hour");
    assert_eq!(
        document["version"],
        bowerbird_metadata_types::build::version()
    );
    assert_eq!(tmdb["paths"][0]["prefix"], "/movie/", "the router's rules");
    assert_eq!(
        tmdb["paths"][0]["values"]["append_to_response"][0], "release_dates",
        "with their values"
    );
    assert_eq!(tmdb["login"], Value::Null, "TMDB has no sign-in");
    assert_eq!(tvdb["login"], "/login", "TheTVDB's sign-in path");
}

#[tokio::test]
async fn every_served_path_with_its_served_query_passes_the_router() {
    let setup = Setup::new(Options::default()).await;
    let relay = setup.relay(clock()).await;
    let (_, document) = about(&relay).await;

    let mut tried = 0;
    for upstream in document["upstreams"].as_array().unwrap() {
        let name = upstream["name"].as_str().unwrap();
        for rule in upstream["paths"].as_array().unwrap() {
            let prefix = rule["prefix"].as_str().unwrap();
            // A prefix ending in `/` takes an id after it.
            let path = if prefix.ends_with('/') {
                format!("{prefix}1")
            } else {
                prefix.to_owned()
            };
            let query: Vec<String> = rule["query"]
                .as_array()
                .unwrap()
                .iter()
                .map(|q| {
                    let q = q.as_str().unwrap();
                    let value = match rule["values"][q][0].as_str() {
                        Some(v) => v.replace('*', "1"),
                        None if q == "year" => "2001".to_owned(),
                        None => "x".to_owned(),
                    };
                    format!("{q}={value}")
                })
                .collect();
            let own = rule["root"] == true;
            let mount = if own {
                String::new()
            } else {
                format!("/{name}")
            };
            let path = if own && path.contains("/imdb/") {
                path.replace('1', "tt1")
            } else {
                path
            };
            let target = format!("{mount}{path}?{}", query.join("&"));
            let got = relay.get(&target).await;
            let body = String::from_utf8_lossy(&got.body);
            assert!(
                !body.contains(r#""error":"unknown_path""#) && !body.contains(r#""error":"query""#),
                "{target}: {body}"
            );
            tried += 1;
        }
    }
    assert_eq!(tried, 12, "every rule of both upstreams, 7 of them own");
}

#[tokio::test]
async fn a_client_older_than_the_minimum_or_naming_none_is_refused_with_426() {
    let setup = Setup::new(Options::default()).await;
    setup.tmdb.route("/3/movie/1", 200, "movie.json").await;
    let relay = setup.relay(clock()).await;
    let older = Some("bowerbird/0.9.9 (+https://example.org)");

    let old = send(as_agent(&relay, "/tmdb/movie/1", older)).await;
    let none = send(as_agent(&relay, "/tmdb/movie/1", None)).await;
    let other = send(as_agent(&relay, "/tmdb/movie/1", Some("curl/8.0"))).await;
    let old_about = send(as_agent(&relay, "/about", older)).await;
    let old_health = send(as_agent(&relay, "/health", None)).await;
    let calls_while_refused = setup.tmdb.calls();
    let at_minimum = send(as_agent(&relay, "/tmdb/movie/1", Some("bowerbird/1.0.0"))).await;
    let newer = send(as_agent(
        &relay,
        "/tmdb/movie/1",
        Some("bowerbird/1.10.0-dev (x)"),
    ))
    .await;

    for (got, what) in [
        (&old, "older"),
        (&none, "no agent"),
        (&other, "not Bowerbird"),
    ] {
        assert_eq!(got.status, 426, "{what}");
        assert_eq!(
            got.body, r#"{"error":"client_too_old"}"#,
            "{what}: the one-field shape"
        );
        assert_eq!(got.header("cache-control"), Some("no-store"), "{what}");
    }
    assert_eq!(calls_while_refused, 0, "the upstream is not asked");
    assert_eq!(old_about.status, 200, "/about answers a too-old client");
    assert_eq!(old_health.status, 200, "/health needs no version");
    assert_eq!(at_minimum.status, 200, "the minimum itself is served");
    assert_eq!(newer.status, 200, "a pre-release orders with its release");
}

#[tokio::test]
async fn made_up_versions_cannot_crowd_out_a_real_one() {
    let setup = Setup::new(Options::default()).await;
    let relay = setup.relay(clock()).await;

    // Below the minimum, not a version, or a probe: none takes a slot.
    for n in 0..100 {
        let agent = format!("bowerbird/0.{n}.0");
        send(as_agent(&relay, "/about", Some(&agent))).await;
        let agent = format!("bowerbird/{n}");
        send(as_agent(&relay, "/about", Some(&agent))).await;
        send(as_agent(&relay, "/health", Some("bowerbird/9.9.9"))).await;
    }
    send(as_agent(&relay, "/about", None)).await;
    send(as_agent(&relay, "/about", Some("bowerbird/1.2.3 (+x)"))).await;
    send(as_agent(&relay, "/tmdb/movie/1", Some("bowerbird/1.2.3"))).await;
    let metrics = relay.metrics().await;
    let labels: Vec<&str> = metrics
        .lines()
        .filter(|l| l.starts_with("relay_requests_by_version_total{"))
        .collect();

    assert_eq!(
        labels,
        [r#"relay_requests_by_version_total{version="1.2.3"} 2"#],
        "the real version, by name"
    );
    assert!(!metrics.contains("127.0.0.1"), "no address");
}

#[tokio::test]
async fn past_64_served_versions_the_rest_count_as_other() {
    let setup = Setup::new(Options::default()).await;
    let relay = setup.relay(clock()).await;

    for n in 0..70 {
        let agent = format!("bowerbird/2.0.{n}");
        send(as_agent(&relay, "/about", Some(&agent))).await;
    }
    let labels = relay
        .metrics()
        .await
        .lines()
        .filter(|l| l.starts_with("relay_requests_by_version_total{"))
        .count();

    assert_eq!(labels, 65, "64 labels, then other");
    assert_eq!(
        relay
            .metric(r#"relay_requests_by_version_total{version="other"}"#)
            .await,
        6,
        "the rest"
    );
}

#[test]
fn the_served_path_fields_are_listed_by_name() {
    // A config field joins the contract only through `about::ServedPath`, whose `From`
    // names every `PathRule` field: adding one without a choice there does not compile.
    let rule: bowerbird_relay::config::PathRule = toml::from_str(
        r#"
prefix = "/movie/"
query = ["a"]
values = { a = ["b"] }
search = true
"#,
    )
    .unwrap();
    let served = serde_json::to_value(bowerbird_relay::about::served_path(&rule)).unwrap();

    assert_eq!(
        served,
        serde_json::json!({ "prefix": "/movie/", "query": ["a"], "values": { "a": ["b"] } }),
        "search stays back"
    );
}

#[tokio::test]
async fn about_names_who_serves_films_and_shows() {
    let setup = Setup::new(Options::default()).await;
    let relay = setup.relay(clock()).await;
    let (_, document) = about(&relay).await;

    assert_eq!(
        document["serves"],
        serde_json::json!({ "films": "tmdb", "shows": "tvdb" })
    );
}

#[tokio::test]
async fn about_leaves_out_what_a_disabled_upstream_would_serve() {
    let setup = Setup::new(Options {
        tvdb_enabled: false,
        ..Options::default()
    })
    .await;
    let relay = setup.relay(clock()).await;
    let (_, document) = about(&relay).await;

    assert_eq!(
        document["serves"],
        serde_json::json!({ "films": "tmdb", "shows": null })
    );
    let names: Vec<&str> = document["upstreams"]
        .as_array()
        .unwrap()
        .iter()
        .map(|u| u["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["tmdb"], "no show paths either");
}

#[tokio::test]
async fn no_pass_through_path_is_under_an_own_one() {
    // A released client reads every rule as a pass-through one and takes the longest prefix
    // a path is under: a pass-through path under a longer own prefix would change its answer.
    let setup = Setup::new(Options::default()).await;
    let relay = setup.relay(clock()).await;
    let (_, document) = about(&relay).await;
    // Bowerbird's `under`: the prefix itself, or a path under it.
    let under = |path: &str, prefix: &str| {
        path.strip_prefix(prefix)
            .is_some_and(|rest| rest.is_empty() || prefix.ends_with('/') || rest.starts_with('/'))
    };

    for upstream in document["upstreams"].as_array().unwrap() {
        let rules = upstream["paths"].as_array().unwrap();
        let prefixes = |root: bool| -> Vec<&str> {
            rules
                .iter()
                .filter(|rule| (rule["root"] == true) == root)
                .map(|rule| rule["prefix"].as_str().unwrap())
                .collect()
        };
        let (own, passed) = (prefixes(true), prefixes(false));
        assert_eq!(
            own.len() + passed.len(),
            rules.len(),
            "root is true or absent"
        );
        assert!(!own.is_empty() && !passed.is_empty(), "{rules:?}");
        for own in &own {
            for passed in &passed {
                let path = format!("{passed}1");
                let asked = if passed.ends_with('/') {
                    &path
                } else {
                    *passed
                };
                assert!(!under(asked, own), "{asked} is under {own}");
            }
        }
    }
}

#[tokio::test]
async fn only_the_own_paths_are_marked_as_called_at_the_root() {
    let setup = Setup::new(Options::default()).await;
    let relay = setup.relay(clock()).await;
    let (_, document) = about(&relay).await;

    let marked: Vec<(&str, &Value)> = document["upstreams"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|u| u["paths"].as_array().unwrap())
        .filter_map(|rule| Some((rule["prefix"].as_str()?, rule.get("root")?)))
        .collect();
    let mut prefixes: Vec<&str> = marked.iter().map(|(prefix, _)| *prefix).collect();
    prefixes.sort_unstable();
    let mut expected: Vec<&str> = OWN_FILM_PATHS
        .iter()
        .chain(&OWN_SHOW_PATHS)
        .copied()
        .collect();
    expected.sort_unstable();
    assert_eq!(prefixes, expected, "absent on every pass-through rule");
    assert!(marked.iter().all(|(_, root)| **root == true));
}

/// Bowerbird's own relay client, built as `main` builds it, pointed at `relay`.
fn bowerbird_client(relay: &common::TestRelay, cache_dir: PathBuf) -> RelayFormat {
    let http = HttpClient::new().unwrap();
    let now: Clock = Arc::new(bowerbird_core::date::now_seconds);
    let install = bowerbird_http::InstallId::parse("made-up-install").unwrap();
    let address = RelayAddress::new(&relay.url(""), &http, Duration::from_secs(10), now, install);
    let cache = Caches::new(cache_dir).file_cache("relay", Duration::from_secs(3600));
    RelayFormat::new(MetadataClient::relayed(
        cache.unwrap(),
        Arc::new(address.unwrap()),
        None,
    ))
}

#[tokio::test]
async fn the_merged_client_asks_and_reads_as_the_relay_serves() {
    let mut setup = Setup::new(Options::default()).await;
    // One workspace, one version: the relay serves the Bowerbird built beside it.
    setup.config = setup.config.replace(
        r#"min_version = "1.0.0""#,
        &format!(
            r#"min_version = "{}""#,
            bowerbird_metadata_types::build::version()
        ),
    );
    common::tvdb_show(&setup.tvdb).await;
    setup
        .tvdb
        .route("/v4/search", 200, "tvdb-search.json")
        .await;
    setup
        .tvdb
        .route("/v4/search/remoteid/tt0810010", 200, "tvdb-remoteid.json")
        .await;
    let relay = setup.relay(clock()).await;

    // `/about` read as the client reads it lists every own path.
    let about: RelayConfig = serde_json::from_slice(&relay.get("/about").await.body).unwrap();
    let listed: Vec<&str> = (about.upstreams.iter())
        .flat_map(|upstream| upstream.paths.iter().flatten())
        .map(|rule| rule.prefix.as_str())
        .collect();
    for own in OWN_FILM_PATHS.iter().chain(&OWN_SHOW_PATHS) {
        assert!(listed.contains(own), "{own}");
    }

    let client = bowerbird_client(&relay, setup.dir.0.join("bowerbird"));
    // Searches as the client spells them, one too long for the relay to take whole.
    let long = format!("  The   Swallows {}", "é".repeat(300));
    for name in ["  The   Swallows ", long.as_str()] {
        let query = TitleQuery {
            kind: Kind::Show,
            name: name.to_owned(),
            year: Some(2019),
        };
        let found = client.search(&query).await.unwrap();
        assert_eq!(found.len(), 3, "every result of {name}");
    }
    // Another spelling of the first search is the relay's cache entry, not a new call.
    let respelled = relay.get("/search/show?year=2019&q=THE%20swallows").await;
    let searches = (setup.tvdb.seen().iter())
        .filter(|r| r.target.starts_with("/v4/search?"))
        .count();
    assert_eq!(respelled.status, 200);
    assert_eq!(searches, 2, "the client's spelling is the relay's key");

    // An IMDb id unpadded in the record is padded on the way out.
    let ids = |tvdb_id, imdb_id: Option<&str>| ExternalIds {
        tvdb_id,
        imdb_id: imdb_id.map(str::to_owned),
        ..ExternalIds::default()
    };
    for asked in [ids(Some(81001), None), ids(None, Some("tt810010"))] {
        let show = client.lookup(Kind::Show, &asked).await.unwrap();
        assert_eq!(show.ids.tvdb_id, Some(81001), "{asked:?}");
    }

    // The relay's 404 `not_found` is the title's absence to the client.
    let missing = client.lookup(Kind::Show, &ids(Some(81999), None)).await;
    assert_eq!(missing.unwrap_err().kind, ErrorKind::NotFound);
}
