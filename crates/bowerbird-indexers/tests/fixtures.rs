//! The fixture harness: every built-in Adapter against its Site responses, in
//! `Adapters/<id>/fixtures/<case>.json`; the README beside them says which were recorded
//! from the real site and which were written by hand. A fixture is a Site response as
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
use bowerbird_indexers::script::{Script, ScriptHost, ScriptLimits};
use bowerbird_indexers::{Adapter, RecordedResponse, built_in, run_recorded};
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
/// recording keeps whatever host it was made against, such as a mirror's.
fn foreign_hosts(adapter: &Adapter, url: &Value, yields: &Value) -> Vec<String> {
    let own: Vec<String> = (adapter.url.iter())
        .filter_map(|url| Url::parse(url).ok()?.host_str().map(str::to_owned))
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
fn every_built_in_adapter_yields_its_fixtures_listings() {
    let host = host();
    let write = std::env::var_os("BOWERBIRD_WRITE_FIXTURES").is_some();
    let mut failures = Vec::new();
    for (id, adapter) in built_in() {
        let cases = cases(&id);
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
            let got = yields(&host, &adapter, &fixture);
            for found in foreign_hosts(&adapter, &fixture["response"]["url"], &got) {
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

#[test]
fn tracker_three_asks_for_the_next_page_by_number() {
    let host = host();
    let adapter = &built_in()[&AdapterId::new("tracker_three")];
    let compiled = host.compile(&adapter.source).unwrap();
    let feed = json!({ "url": "https://tracker-three.example/", "next": 2, "categories": ["hd"] });
    let request: Value = host.call(&compiled, "feed_request", &feed).unwrap();
    let url = Url::parse(request["url"].as_str().unwrap()).unwrap();
    assert!(
        url.query_pairs().any(|(k, v)| k == "page_no" && v == "2"),
        "{url}"
    );
}

/// `category[]` and `scope` of tracker_three's search for Ahdepviimuc handed
/// `categories`.
fn tracker_three_search(categories: &[&str]) -> (Vec<String>, String) {
    let host = host();
    let adapter = &built_in()[&AdapterId::new("tracker_three")];
    let compiled = host.compile(&adapter.source).unwrap();
    let query = json!({
        "kind": "film", "name": "Ahdepviimuc", "ids": { "imdb_id": "tt90000205" },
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

/// #1856: one episode is asked by the show's name and its tag, and the site's answer to
/// those words parses to that episode's Releases.
#[test]
fn tracker_three_finds_one_episode_by_its_name_and_tag() {
    let host = host();
    let adapter = &built_in()[&AdapterId::new("tracker_three")];
    let compiled = host.compile(&adapter.source).unwrap();
    let query = json!({
        "kind": "show", "name": "Made Up Show", "ids": { "tvdb_id": 1 },
        "season": 1, "number": 7, "url": "https://tracker-three.example/", "next": null,
        "categories": ["dvdser", "dvdser_dub", "hdser", "hdser_dub", "xvidser", "xvidser_dub"],
    });
    let request: Value = host.call(&compiled, "search_request", &query).unwrap();
    assert_eq!(request["terms"], "Made Up Show S01E07");
    let url = Url::parse(request["url"].as_str().unwrap()).unwrap();
    let asked: Vec<(String, String)> = (url.query_pairs().into_owned())
        .filter(|(k, _)| k == "words" || k == "field")
        .collect();
    assert_eq!(
        asked,
        [
            ("field".to_owned(), "name".to_owned()),
            ("words".to_owned(), "Made Up Show S01E07".to_owned())
        ]
    );
    let path = folder("tracker_three").join("search-episode.json");
    let fixture: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    assert_eq!(fixture["response"]["url"], request["url"]);
    let names: Vec<String> = (yields(&host, adapter, &fixture)["listings"].as_array())
        .unwrap()
        .iter()
        .map(|listing| listing["name"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        names,
        [
            "Made.Up.Show.S01E07.720p.WEB.h264-NOONE",
            "Made.Up.Show.S01E07.2160p.WEB.h265-NOONE",
            "Made.Up.Show.S01E07.1080p.WEB.H264.HUN-NOONE",
        ]
    );
}

/// The filter tracker_one's `search_request` sends for Junbip, and the request's state.
fn junbip_filter(
    host: &ScriptHost,
    adapter: &Script,
    season: u32,
    number: Option<u32>,
    next: Value,
) -> (Value, Value) {
    let query = json!({
        "kind": "show", "name": "Junbip", "ids": { "tvdb_id": 900010 },
        "season": season, "number": number, "url": "https://tracker-one.example/", "next": next,
    });
    let request: Value = host.call(adapter, "search_request", &query).unwrap();
    (
        request["json"]["params"][1].clone(),
        request["state"].clone(),
    )
}

fn tracker_one(host: &ScriptHost) -> Script {
    let adapter = &built_in()[&AdapterId::new("tracker_one")];
    host.compile(&adapter.source).unwrap()
}

#[test]
fn tracker_one_finds_an_episode_by_its_own_torrents() {
    let host = host();
    let adapter = tracker_one(&host);
    let (filter, _) = junbip_filter(&host, &adapter, 1, Some(1), Value::Null);
    assert_eq!(
        filter,
        json!({ "tvdb": "900010", "category": "Episode", "name": "S01E%01%" })
    );
    let query = json!({
        "kind": "show", "name": "Junbip", "ids": { "tvdb_id": 900010 },
        "season": 1, "number": 1, "url": "https://tracker-one.example/", "next": null,
    });
    let request: Value = host.call(&adapter, "search_request", &query).unwrap();
    assert_eq!(
        request["terms"],
        "category=Episode name=S01E%01% tvdb=900010"
    );
}

#[test]
fn tracker_one_searches_a_season_s_packs_then_its_episodes() {
    let host = host();
    let adapter = tracker_one(&host);
    let (filter, _) = junbip_filter(&host, &adapter, 2, None, Value::Null);
    assert_eq!(
        filter,
        json!({ "tvdb": "900010", "category": "Season", "name": "Season 2%" })
    );
    // {episodes: 0} is recorded-season's `next`.
    let (filter, state) = junbip_filter(&host, &adapter, 2, None, json!({ "episodes": 0 }));
    assert_eq!(
        filter,
        json!({ "tvdb": "900010", "category": "Episode", "name": "S02E%" })
    );
    // A borrowed empty answer (Mecanajje's): `parse` ignores the query.
    let path = folder("tracker_one").join("recorded-episode-nothing.json");
    let fixture: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let mut response = fixture["response"].clone();
    response["state"] = state;
    let page: Value = host.call(&adapter, "parse", &response).unwrap();
    assert_eq!(page["next"], Value::Null);
}
