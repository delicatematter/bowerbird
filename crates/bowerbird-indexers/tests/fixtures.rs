//! The fixture harness: every built-in Adapter against its Site responses, in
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

/// `variables` reach `search_request` and its request: a plain one as the Tracker gives it, a
/// secret one as its marker.
#[test]
fn a_header_named_by_a_variable_carries_the_keys_marker() {
    let host = host();
    let adapter = &built_in()[&AdapterId::new("example-key")];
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
    let adapter = &built_in()[&AdapterId::new("example-form")];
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
