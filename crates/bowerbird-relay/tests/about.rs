//! `/about` and `/settings`, which every client fetches, and the version every request names.

#![allow(clippy::unwrap_used, reason = "a failure should be loud")]

use crate::common;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use bowerbird_core::plugin::{MetadataSource as _, TitleQuery};
use bowerbird_core::{ErrorKind, ExternalIds, Kind};
use bowerbird_http::cache::Caches;
use bowerbird_http::{
    Clock, HttpClient, MetadataClient, RELAY_RATE_LIMIT, RateLimit, RelayAddress,
};
use bowerbird_metadata::RelayFormat;
use bowerbird_metadata_api::relay::{FILM_PATHS, SHOW_PATHS, TMDB_SHOW_PATHS};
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
async fn about_serves_the_paths_and_the_minimum_version() {
    let setup = Setup::new(Options::default()).await;
    let relay = setup.relay(clock()).await;

    let (got, document) = about(&relay).await;
    let tmdb = &document["upstreams"][0];
    let tvdb = &document["upstreams"][1];

    assert_eq!(got.header("cache-control"), Some("no-store"));
    assert_eq!(document["min_version"], "1.0.0", "as configured");
    assert_eq!(
        document["version"],
        bowerbird_metadata_api::metadata_types::build::version()
    );
    let prefixes = |upstream: &Value| -> Vec<String> {
        let paths = upstream["paths"].as_array().unwrap();
        let prefix = |rule: &Value| rule["prefix"].as_str().unwrap().to_owned();
        paths.iter().map(prefix).collect()
    };
    let films = [FILM_PATHS.as_slice(), &TMDB_SHOW_PATHS].concat();
    assert_eq!(prefixes(tmdb), films, "all that TMDB answers");
    assert_eq!(prefixes(tvdb), SHOW_PATHS, "and TheTVDB");
    assert_eq!(tmdb["paths"][0]["query"], serde_json::json!(["q", "year"]));
}

#[tokio::test]
async fn settings_serves_the_rate_limit_bowerbird_reads() {
    let mut setup = Setup::new(Options::default()).await;
    let default = setup.relay(clock()).await;
    setup.config = setup.config.replace(
        "[[upstream]]\nname = \"tmdb\"",
        "[rate_limit]\ncalls_per_minute = 30\nat_once = 5\n\n[[upstream]]\nname = \"tmdb\"",
    );
    let set = setup.relay(clock()).await;

    for (relay, served) in [
        (&default, RELAY_RATE_LIMIT),
        (&set, RateLimit::per_minute(30, 5)),
    ] {
        let got = relay.get("/settings").await;
        assert_eq!(
            got.header("cache-control"),
            Some("no-store"),
            "every fetch reaches the Worker that counts installs"
        );
        let client = relay_client(relay, setup.dir.0.join("bowerbird"));
        assert_eq!(client.served_rate_limit().await.unwrap(), served);
    }
}

#[tokio::test]
async fn every_served_path_with_its_served_query_passes_the_router() {
    let setup = Setup::new(Options::default()).await;
    let relay = setup.relay(clock()).await;
    let (_, document) = about(&relay).await;

    let mut tried = 0;
    for upstream in document["upstreams"].as_array().unwrap() {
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
                    let value = if q == "year" { "2001" } else { "x" };
                    format!("{q}={value}")
                })
                .collect();
            let path = match path.contains("/imdb/") {
                true => path.replace('1', "tt1"),
                false => path,
            };
            let target = format!("{path}?{}", query.join("&"));
            let got = relay.get(&target).await;
            let body = String::from_utf8_lossy(&got.body);
            assert!(
                !body.contains(r#""error":"unknown_path""#) && !body.contains(r#""error":"query""#),
                "{target}: {body}"
            );
            tried += 1;
        }
    }
    assert_eq!(tried, 11, "every rule of both upstreams");
}

#[tokio::test]
async fn a_client_older_than_the_minimum_or_naming_none_is_refused_with_426() {
    let setup = Setup::new(Options::default()).await;
    setup.tmdb.route("/3/movie/1", 200, "tmdb-movie.json").await;
    let relay = setup.relay(clock()).await;
    let older = Some("bowerbird/0.9.9 (+https://example.org)");

    let old = send(as_agent(&relay, "/film/tmdb/1", older)).await;
    let none = send(as_agent(&relay, "/film/tmdb/1", None)).await;
    let other = send(as_agent(&relay, "/film/tmdb/1", Some("curl/8.0"))).await;
    let old_about = send(as_agent(&relay, "/about", older)).await;
    let old_settings = send(as_agent(&relay, "/settings", older)).await;
    let old_health = send(as_agent(&relay, "/health", None)).await;
    let calls_while_refused = setup.tmdb.calls();
    let at_minimum = send(as_agent(&relay, "/film/tmdb/1", Some("bowerbird/1.0.0"))).await;
    let newer = send(as_agent(
        &relay,
        "/film/tmdb/1",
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
    assert_eq!(old_settings.status, 200, "and so does /settings");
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
    send(as_agent(&relay, "/film/tmdb/1", Some("bowerbird/1.2.3"))).await;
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

fn bowerbird_client(relay: &common::TestRelay, cache_dir: PathBuf) -> RelayFormat {
    RelayFormat::new(relay_client(relay, cache_dir))
}

/// Bowerbird's own relay client, built as `main` builds it, pointed at `relay`.
fn relay_client(relay: &common::TestRelay, cache_dir: PathBuf) -> MetadataClient {
    let http = HttpClient::new().unwrap();
    let now: Clock = Arc::new(bowerbird_core::date::now_seconds);
    let install = bowerbird_http::InstallId::parse("made-up-install").unwrap();
    let address = RelayAddress::new(&relay.url(""), &http, now, install);
    let cache = Caches::new(cache_dir).file_cache("relay", Duration::from_secs(3600));
    MetadataClient::relayed(cache.unwrap(), Arc::new(address), RELAY_RATE_LIMIT)
}

#[tokio::test]
async fn the_merged_client_asks_and_reads_as_the_relay_serves() {
    let mut setup = Setup::new(Options::default()).await;
    // One workspace, one version: the relay serves the Bowerbird built beside it.
    setup.config = setup.config.replace(
        r#"min_version = "1.0.0""#,
        &format!(
            r#"min_version = "{}""#,
            bowerbird_metadata_api::metadata_types::build::version()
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

    let slug = br#"{"data":{"id":81001}}"#.to_vec();
    let path = "/v4/series/slug/the-swallows";
    setup.tvdb.body_route(path, slug).await;
    let named = client.tvdb_id_by_slug("the-swallows").await;
    assert_eq!(named.unwrap(), 81001);
    let listed = br#"{"id":91001,"name":"The Swallows"}"#.to_vec();
    setup.tmdb.body_route("/3/tv/91001", listed).await;
    let by_tmdb = ExternalIds {
        tmdb_id: Some(91001),
        ..ExternalIds::default()
    };
    let listed = client.tmdb_show(&by_tmdb).await.unwrap().unwrap();
    assert_eq!(listed.name, "The Swallows");
    let unlisted = client.tmdb_show(&ids(Some(81999), None)).await.unwrap();
    assert_eq!(unlisted, None, "not found is an answer");

    // The relay's 404 `not_found` is the title's absence to the client.
    for kind in [Kind::Show, Kind::Film] {
        let missing = client.lookup(kind, &ids(Some(81999), None)).await;
        assert_eq!(missing.unwrap_err().kind, ErrorKind::NotFound, "{kind}");
    }
}
