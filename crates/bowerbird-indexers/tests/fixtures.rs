//! The fixture harness: every built-in Indexer script against its Site responses, in
//! `scripts/<id>/fixtures/<case>.json`; the README beside them says which were recorded
//! from the real site and which were written by hand. A fixture is a Site response as
//! `indexer_response` returns one (`function`, `response`) and what `parse` must yield:
//! its Listings, `next` and what the contract check dropped, or a typed failure. A
//! `login` fixture yields the next Site request of the sign-in, `null` once signed in.
//! `BOWERBIRD_WRITE_FIXTURES=1` rewrites each `yields` from the script as it is.
//!
//! For a new site: call `indexer_response`, save `function` and `response` as a case, run
//! `BOWERBIRD_WRITE_FIXTURES=1 cargo test -p bowerbird-indexers --test fixtures`, and read
//! the `yields` it wrote. A real tracker's response is scrubbed first: every key,
//! passkey, user name and account id it carries is replaced.
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]
#![allow(
    clippy::disallowed_methods,
    reason = "the test reads and writes its own fixtures"
)]

use std::path::{Path, PathBuf};

use bowerbird_core::Access;
use bowerbird_core::id::{IndexerId, IndexerScriptId};
use bowerbird_indexers::{Contract, Hosts, IndexerScript, ListingPage, built_in};
use bowerbird_script::{Script, ScriptHost, ScriptLimits};
use regex::Regex;
use serde_json::{Value, json};
use url::Url;

fn folder(script: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("scripts/{script}/fixtures"))
}

fn host() -> ScriptHost {
    let mut host = ScriptHost::new(ScriptLimits::default());
    bowerbird_indexers::register_host_functions(host.engine_mut());
    host
}

/// What `parse` makes of a fixture's response: the Listing page and what the contract
/// dropped, or the typed failure thrown.
fn yields(host: &ScriptHost, id: &str, script: &IndexerScript, fixture: &Value) -> Value {
    let compiled = host.compile(&script.source).unwrap();
    let response = &fixture["response"];
    let (function, input) = if fixture["function"] == "login" {
        // The Indexer's url: the sign-in page's folder.
        let url = response["url"].as_str().unwrap();
        let folder = &url[..=url.rfind('/').unwrap()];
        ("login", json!({ "url": folder, "response": response }))
    } else {
        ("parse", response.clone())
    };
    let parsed = match host.call::<Value, Value>(&compiled, function, &input) {
        Ok(parsed) => parsed,
        Err(error) => {
            let failure = error
                .thrown
                .as_ref()
                .and_then(|t| t.get("failure").cloned());
            assert!(failure.is_some(), "{id}: {function}: {error}");
            return json!({ "failure": failure });
        }
    };
    if function == "login" {
        return json!({ "request": parsed });
    }
    let page: ListingPage = serde_json::from_value(parsed)
        .unwrap_or_else(|error| panic!("{id}: parse: not a Listing page: {error}"));
    // Markers stand for values; any value fills them for the host check.
    let names = script.access.iter().chain(&script.link_access);
    let access = names.fold(Access::default(), |access, name| {
        access.with(name, &format!("fixture-{name}"))
    });
    let url = Url::parse(response["url"].as_str().unwrap()).unwrap();
    let hosts = Hosts::new(
        script
            .hosts
            .iter()
            .cloned()
            .chain(url.host_str().map(str::to_owned)),
    );
    let indexer_id = IndexerId::new(id);
    let contract = Contract {
        indexer_id: &indexer_id,
        access: &access,
        hosts: &hosts,
        feed: fixture["function"] == "feed_request",
    };
    let checked = contract.check(page.listings.clone());
    json!({ "listings": page.listings, "next": page.next, "dropped": checked.dropped })
}

/// Tokens that look like a key: 16 or more letters, digits, `-` or `_`, with a letter and
/// a digit. An info hash (40 hex digits) is not one.
fn keys_in(text: &str) -> Vec<String> {
    let token = Regex::new(r"[A-Za-z0-9_\-]{16,}").unwrap();
    token
        .find_iter(text)
        .map(|found| found.as_str())
        .filter(|token| {
            token.bytes().any(|b| b.is_ascii_alphabetic())
                && token.bytes().any(|b| b.is_ascii_digit())
                && !(token.len() == 40 && token.bytes().all(|b| b.is_ascii_hexdigit()))
        })
        .map(str::to_owned)
        .collect()
}

/// Hosts of the response and its Listings' links that are not the script's own: a
/// recording keeps whatever host it was made against, such as a mirror's.
fn foreign_hosts(script: &IndexerScript, url: &Value, yields: &Value) -> Vec<String> {
    let own: Vec<String> = (script.url.iter())
        .filter_map(|url| Url::parse(url).ok()?.host_str().map(str::to_owned))
        .chain(script.hosts.iter().cloned())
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

#[test]
fn every_built_in_script_yields_its_fixtures_listings() {
    let host = host();
    let write = std::env::var_os("BOWERBIRD_WRITE_FIXTURES").is_some();
    let mut failures = Vec::new();
    for (id, script) in built_in() {
        let mut cases: Vec<PathBuf> = std::fs::read_dir(folder(id.as_str()))
            .map(|entries| entries.map(|entry| entry.unwrap().path()).collect())
            .unwrap_or_default();
        cases.retain(|path| path.extension().is_some_and(|e| e == "json"));
        cases.sort();
        if cases.is_empty() {
            failures.push(format!(
                "{id}: no fixtures in {}",
                folder(id.as_str()).display()
            ));
        }
        for path in cases {
            let case = format!("{id}/{}", path.file_name().unwrap().to_string_lossy());
            let text = std::fs::read_to_string(&path).unwrap();
            for key in keys_in(&text) {
                failures.push(format!("{case}: holds what looks like a real key: {key}"));
            }
            let mut fixture: Value = serde_json::from_str(&text).unwrap();
            let got = yields(&host, id.as_str(), &script, &fixture);
            for found in foreign_hosts(&script, &fixture["response"]["url"], &got) {
                failures.push(format!("{case}: names a host not the script's: {found}"));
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

#[test]
fn a_key_in_a_fixture_is_found_by_its_look() {
    let text = r#"{"link": "http://site/dl/1?passkey=PLACEHOLDER",
             "magnet": "magnet:?xt=urn:btih:2a58af6c349fb369fa5441618d12125cff47a7e2",
             "name": "Dune.2021.1080p.BluRay.x264-PLUME",
             "marker": "⟦access:passkey⟧", "at": "2026-12-12T18:07:27Z"}"#;
    assert_eq!(keys_in(text), ["a3f9c2e81b7d4f6a9c0e2b5d8f1a4c7e"]);
}

#[test]
fn tracker_three_asks_for_the_next_page_by_number() {
    let host = host();
    let script = &built_in()[&IndexerScriptId::new("tracker_three")];
    let compiled = host.compile(&script.source).unwrap();
    let feed = json!({ "url": "https://tracker-three.example/", "next": 2, "categories": ["hd"] });
    let request: Value = host.call(&compiled, "feed_request", &feed).unwrap();
    let url = Url::parse(request["url"].as_str().unwrap()).unwrap();
    assert!(
        url.query_pairs().any(|(k, v)| k == "page_no" && v == "2"),
        "{url}"
    );
}

/// `category[]` and `scope` of tracker_three's search for Oppenheimer handed
/// `categories`.
fn tracker_three_search(categories: &[&str]) -> (Vec<String>, String) {
    let host = host();
    let script = &built_in()[&IndexerScriptId::new("tracker_three")];
    let compiled = host.compile(&script.source).unwrap();
    let query = json!({
        "kind": "film", "name": "Oppenheimer", "ids": { "imdb_id": "tt15398776" },
        "url": "https://tracker-three.example/", "next": null,
        "categories": categories,
    });
    let request: Value = host.call(&compiled, "search_request", &query).unwrap();
    let url = Url::parse(request["url"].as_str().unwrap()).unwrap();
    let pairs: Vec<(String, String)> = url.query_pairs().into_owned().collect();
    let ticked = pairs.iter().filter(|(k, _)| k == "category[]");
    let scope = pairs.iter().find(|(k, _)| k == "scope").unwrap();
    (ticked.map(|(_, v)| v.clone()).collect(), scope.1.clone())
}

#[test]
fn tracker_three_searches_the_categories_handed_or_every_one() {
    assert_eq!(
        tracker_three_search(&["hd", "hd_dub"]),
        (
            vec!["hd".to_owned(), "hd_dub".to_owned()],
            "selected".to_owned()
        )
    );
    // `every_category`: the site's `every` when no category is ticked.
    assert_eq!(tracker_three_search(&[]), (vec![], "every".to_owned()));
}

/// The filter tracker_one's `search_request` sends for Ludwig, and the request's state.
fn ludwig_filter(
    host: &ScriptHost,
    script: &Script,
    season: u32,
    number: Option<u32>,
    next: Value,
) -> (Value, Value) {
    let query = json!({
        "kind": "show", "name": "Ludwig", "ids": { "tvdb_id": 435298 },
        "season": season, "number": number, "url": "https://tracker-one.example/", "next": next,
    });
    let request: Value = host.call(script, "search_request", &query).unwrap();
    (
        request["json"]["params"][1].clone(),
        request["state"].clone(),
    )
}

fn tracker_one(host: &ScriptHost) -> Script {
    let script = &built_in()[&IndexerScriptId::new("tracker_one")];
    host.compile(&script.source).unwrap()
}

#[test]
fn tracker_one_finds_an_episode_by_its_own_torrents() {
    let host = host();
    let script = tracker_one(&host);
    let (filter, _) = ludwig_filter(&host, &script, 1, Some(1), Value::Null);
    assert_eq!(
        filter,
        json!({ "tvdb": "435298", "category": "Episode", "name": "S01E%01%" })
    );
}

#[test]
fn tracker_one_searches_a_season_s_packs_then_its_episodes() {
    let host = host();
    let script = tracker_one(&host);
    let (filter, _) = ludwig_filter(&host, &script, 2, None, Value::Null);
    assert_eq!(
        filter,
        json!({ "tvdb": "435298", "category": "Season", "name": "Season 2%" })
    );
    // {episodes: 0} is recorded-season's `next`.
    let (filter, state) = ludwig_filter(&host, &script, 2, None, json!({ "episodes": 0 }));
    assert_eq!(
        filter,
        json!({ "tvdb": "435298", "category": "Episode", "name": "S02E%" })
    );
    // A borrowed empty answer (Severance's): `parse` ignores the query.
    let path = folder("tracker_one").join("recorded-episode-nothing.json");
    let fixture: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let mut response = fixture["response"].clone();
    response["state"] = state;
    let page: Value = host.call(&script, "parse", &response).unwrap();
    assert_eq!(page["next"], Value::Null);
}
