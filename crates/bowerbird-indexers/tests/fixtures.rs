//! The fixture harness: every shipped Adapter against its Site responses, in
//! `adapters/<id>/fixtures/<case>.json`. A fixture is a Site response as
//! `indexer_response` returns one (`function`, `response`) and what `parse` must yield:
//! its Listings, `next` and what the contract check dropped, or a typed failure. A
//! `login` fixture yields the next Site request of the sign-in, `null` once signed in.
//! `BOWERBIRD_WRITE_FIXTURES=1` rewrites each `yields` from the Adapter as it is.
//!
//! For a new site: call `indexer_response`, save `function` and `response` as a case, put
//! it through the Fixture scrubber (`examples/scrub.rs` in `bowerbird-http`), make up its
//! titles, names, ids and info hashes in the same shape, run
//! `BOWERBIRD_WRITE_FIXTURES=1 cargo test -p bowerbird-indexers --test fixtures`, and read
//! the `yields` it wrote.
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]
#![allow(
    clippy::disallowed_methods,
    reason = "the test reads and writes its own fixtures"
)]

use std::path::{Path, PathBuf};

use bowerbird_core::id::AdapterId;
use bowerbird_indexers::script::{ScriptHost, ScriptLimits};
use bowerbird_indexers::{Adapter, RecordedResponse, run_recorded, shipped};
use serde_json::{Value, json};
use url::Url;

fn folder(adapter: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("adapters/{adapter}/fixtures"))
}

fn host() -> ScriptHost {
    let mut host = ScriptHost::new(ScriptLimits::default());
    bowerbird_indexers::register_host_functions(host.engine_mut());
    host
}

/// What the Adapter makes of a fixture's response, as `run_recorded` says.
fn yields(host: &ScriptHost, adapter: &Adapter, fixture: &Value) -> Value {
    let compiled = host.compile(&adapter.source).unwrap();
    let recorded: RecordedResponse = serde_json::from_value(fixture.clone()).unwrap();
    serde_json::to_value(run_recorded(host, &compiled, adapter, None, &recorded).yields).unwrap()
}

/// Hosts of the response and its Listings' links that are not the Adapter's own: a
/// recording keeps whatever host it was made against, such as a mirror's. One with no `url`
/// of its own is recorded at `tracker.example`.
fn foreign_hosts(adapter: &Adapter, url: &Value, yields: &Value) -> Vec<String> {
    let site = adapter.url.as_deref().unwrap_or("https://tracker.example/");
    let own: Vec<String> = (Url::parse(site).ok().iter())
        .filter_map(|url| url.host_str().map(str::to_owned))
        .chain(adapter.hosts.iter().cloned())
        .collect();
    let listings = yields["listings"].as_array().cloned().unwrap_or_default();
    let urls = listings
        .iter()
        .flat_map(|listing| [&listing["link"], &listing["info_url"]])
        .chain([url])
        .filter_map(|url| Url::parse(url.as_str()?).ok());
    urls.filter_map(|url| url.host_str().map(str::to_owned))
        .filter(|host| !own.contains(host))
        .collect()
}

fn cases(id: &AdapterId) -> Vec<PathBuf> {
    let mut cases: Vec<PathBuf> = std::fs::read_dir(folder(id.as_str()))
        .map(|entries| entries.map(|entry| entry.unwrap().path()).collect())
        .unwrap_or_default();
    cases.retain(|path| path.extension().is_some_and(|e| e == "json"));
    cases.sort();
    cases
}

#[test]
fn every_shipped_adapter_yields_its_fixtures_listings() {
    let host = host();
    let write = std::env::var_os("BOWERBIRD_WRITE_FIXTURES").is_some();
    let mut failures = Vec::new();
    for (id, adapter) in shipped() {
        let cases = cases(id);
        if cases.is_empty() {
            failures.push(format!(
                "{id}: no fixtures in {}",
                folder(id.as_str()).display()
            ));
        }
        for path in cases {
            let case = format!("{id}/{}", path.file_name().unwrap().to_string_lossy());
            let text = std::fs::read_to_string(&path).unwrap();
            let mut fixture: Value = serde_json::from_str(&text).unwrap();
            let got = yields(&host, adapter, &fixture);
            for found in foreign_hosts(adapter, &fixture["response"]["url"], &got) {
                failures.push(format!("{case}: names a host not the Adapter's: {found}"));
            }
            if write {
                fixture["yields"] = got;
                let pretty = serde_json::to_string_pretty(&fixture).unwrap() + "\n";
                std::fs::write(&path, pretty).unwrap();
            } else if got != fixture["yields"] {
                failures.push(format!(
                    "{case}: yields\n{}\nnot as recorded",
                    serde_json::to_string_pretty(&got).unwrap()
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// `variables` reach `search_request` and its request: a plain one as the Tracker gives it, a
/// secret one as its marker.
#[test]
fn a_header_named_by_a_variable_carries_the_keys_marker() {
    let host = host();
    let adapter = &shipped()[&AdapterId::new("example-key")];
    let compiled = host.compile(&adapter.source).unwrap();
    let query = json!({
        "kind": "show", "name": "Junbip", "ids": { "tvdb_id": 900010 }, "season": 1, "number": 1,
        "url": "https://key.example/", "next": null,
        "variables": { "api_key": "⟦access:api_key⟧", "key_header": "X-Key", "path": "v2", "passkey": null },
    });
    let request: Value = host.call(&compiled, "search_request", &query).unwrap();
    assert_eq!(request["url"], "https://key.example/v2");
    assert_eq!(request["headers"], json!({ "X-Key": "⟦access:api_key⟧" }));
    assert_eq!(request["terms"], "tag=S01E01 tvdb=900010");
}

#[test]
fn an_episode_is_asked_by_its_shows_name_and_tag() {
    let host = host();
    let adapter = &shipped()[&AdapterId::new("example-form")];
    let compiled = host.compile(&adapter.source).unwrap();
    let query = json!({
        "kind": "show", "name": "Junbip", "ids": { "imdb_id": "tt0000003" }, "season": 1,
        "number": 7, "categories": ["show"], "url": "https://form.example/", "next": null,
    });
    let request: Value = host.call(&compiled, "search_request", &query).unwrap();
    assert_eq!(request["terms"], "Junbip S01E07");
    let url = request["url"].as_str().unwrap();
    assert!(url.contains("words=Junbip%20S01E07"), "{url}");
}

/// What a shipped Adapter asks of a site for `query`, the Adapter's defaults filled in: its URL,
/// percent-decoded, and the whole request.
fn asked(id: &str, function: &str, mut input: Value, variables: Value) -> (String, Value) {
    let host = host();
    let adapter = &shipped()[&AdapterId::new(id)];
    let compiled = host.compile(&adapter.source).unwrap();
    input["url"] = json!("https://tracker.example/");
    let mut all = json!({});
    for variable in adapter.variables.as_slice() {
        all[variable.name.as_str()] = json!(variable.default);
    }
    for (name, value) in variables.as_object().unwrap() {
        all[name] = value.clone();
    }
    input["variables"] = all;
    let request: Value = host.call(&compiled, function, &input).unwrap();
    let url = Url::parse(request["url"].as_str().unwrap()).unwrap();
    let mut pairs: Vec<String> = (url.query_pairs())
        .map(|(name, value)| format!("{name}={value}"))
        .collect();
    pairs.sort();
    (format!("{} {}", url.path(), pairs.join(" ")), request)
}

fn film() -> Value {
    json!({
        "kind": "film", "name": "Junbip", "year": 2021,
        "ids": { "imdb_id": "tt0000003", "tmdb_id": 900001 },
    })
}

fn episode() -> Value {
    json!({
        "kind": "show", "name": "Junbip", "ids": { "tvdb_id": 900010 }, "season": 1, "number": 7,
    })
}

#[test]
fn torznab_asks_by_what_its_tracker_says_the_site_knows() {
    let ask = |query, variables| asked("torznab", "search_request", query, variables).0;
    assert_eq!(
        ask(film(), json!({ "path": "api/v1" })),
        "/api/v1 cat=2000 extended=1 imdbid=tt0000003 limit=100 offset=0 t=movie"
    );
    assert_eq!(
        ask(film(), json!({ "film_by": "Name" })),
        "/api cat=2000 extended=1 limit=100 offset=0 q=Junbip 2021 t=search"
    );
    assert_eq!(
        ask(episode(), json!({})),
        "/api cat=5000 ep=7 extended=1 limit=100 offset=0 q=Junbip season=1 t=tvsearch"
    );
    assert_eq!(
        ask(episode(), json!({ "show_by": "TVDB id" })),
        "/api cat=5000 ep=7 extended=1 limit=100 offset=0 season=1 t=tvsearch tvdbid=900010"
    );
}

#[test]
fn a_torznab_key_goes_in_the_address_or_the_header_named() {
    let key = "⟦access:api_key⟧";
    let ask = |header: Value| {
        let variables = json!({ "api_key": key, "key_header": header });
        asked("torznab", "feed_request", json!({}), variables)
    };
    let (url, request) = ask(Value::Null);
    assert!(url.contains("apikey=⟦access:api_key:pct⟧"), "{url}");
    assert_eq!(request["headers"], json!({}));
    let (url, request) = ask(json!("X-Api-Key"));
    assert!(!url.contains("apikey"), "{url}");
    assert_eq!(request["headers"], json!({ "X-Api-Key": key }));
    let (_, request) = ask(json!("Authorization"));
    let bearer = format!("Bearer {key}");
    assert_eq!(request["headers"], json!({ "Authorization": bearer }));
}

#[test]
fn unit3d_asks_by_id_in_the_categories_given() {
    let ask = |query, variables| asked("unit3d", "search_request", query, variables).0;
    assert_eq!(
        ask(film(), json!({ "film_categories": "1, 7" })),
        "/api/torrents/filter categories[0]=1 categories[1]=7 page=1 perPage=50 \
         sortDirection=desc sortField=created_at tmdbId=900001"
    );
    assert_eq!(
        ask(episode(), json!({})),
        "/api/torrents/filter categories[0]=2 episodeNumber=7 page=1 perPage=50 seasonNumber=1 \
         sortDirection=desc sortField=created_at tvdbId=900010"
    );
}

#[test]
fn nexusphp_asks_by_name_with_the_tag_or_year_first() {
    let ask = |query| asked("nexusphp", "search_request", query, json!({})).0;
    assert_eq!(
        ask(film()),
        "/api/v1/torrents filter[category][in]=401 filter[title]=2021 Junbip page=1 \
         per_page=100 sorts=-id"
    );
    assert_eq!(
        ask(episode()),
        "/api/v1/torrents filter[category][in]=402,403,404,405 filter[title]=S01E07 Junbip \
         page=1 per_page=100 sorts=-id"
    );
}

/// A shipped Adapter for one site leaves nothing but its Secrets to type.
#[test]
fn a_shipped_adapter_with_an_address_asks_only_for_secrets() {
    let single: Vec<_> = (shipped().iter())
        .filter(|(id, adapter)| !id.as_str().starts_with("example-") && adapter.url.is_some())
        .collect();
    assert_eq!(single.len(), 3);
    for (id, adapter) in single {
        for variable in adapter.variables.as_slice() {
            assert!(variable.secret, "{id}: {}", variable.name);
        }
    }
}
