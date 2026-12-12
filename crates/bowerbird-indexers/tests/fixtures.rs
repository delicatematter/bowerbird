//! The fixture harness: every built-in Indexer script against its recorded Site responses,
//! in `scripts/<id>/fixtures/<case>.json`. A fixture is a Site response as
//! `indexer_response` returns one (`function`, `response`) and what `parse` must yield:
//! its Listings, `next` and what the contract check dropped, or a typed failure. A
//! `login` fixture yields the next Site request of the sign-in, `null` once signed in.
//! `BOWERBIRD_WRITE_FIXTURES=1` rewrites each `yields` from the script as it is.
//!
//! For a new site: call `indexer_response`, save `function` and `response` as a case, run
//! `BOWERBIRD_WRITE_FIXTURES=1 cargo test -p bowerbird-indexers --test fixtures`, and read
//! the `yields` it wrote. The built-in ones are recorded from the Stubs by the ignored
//! `record_fixtures`. A real tracker's response is scrubbed first: its host becomes
//! `tracker.example`, and its name, user names and account ids are removed.
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]
#![allow(
    clippy::disallowed_methods,
    reason = "the test reads and writes its own fixtures"
)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use bowerbird_core::Access;
use bowerbird_core::id::{IndexerId, IndexerScriptId};
use bowerbird_core::plugin::{IndexerProtocol, SearchQuery};
use bowerbird_core::{ExternalIds, Kind};
use bowerbird_http::{HttpClient, HttpSettings};
use bowerbird_indexers::{
    Contract, Hosts, IndexerScript, IndexerScripts, Indexers, ListingPage, built_in,
};
use bowerbird_script::{ScriptHost, ScriptSettings};
use bowerbird_stubs::{
    QbittorrentStubSettings, SITE_API_KEY, SITE_COOKIE, SITE_PASSKEY, SITE_PASSWORD, SITE_USER,
    StubSettings, Stubs,
};
use bowerbird_torznab::Indexer;
use regex::Regex;
use serde_json::{Value, json};
use tokio::sync::watch;
use url::Url;

fn folder(script: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("scripts/{script}/fixtures"))
}

fn host() -> ScriptHost {
    let mut host = ScriptHost::new(ScriptSettings::default());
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
    let access = (script.access.iter()).fold(Access::default(), |access, name| {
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
        categories: &script.categories,
        feed: fixture["function"] == "feed_request",
    };
    let checked = contract.check(page.listings.clone());
    json!({ "listings": page.listings, "next": page.next, "dropped": checked.dropped })
}

/// Tokens that look like a key: 16 or more letters, digits, `-` or `_`, with a letter and
/// a digit. An info hash (40 hex digits) is not one; the Stub keys are allowed by value.
fn keys_in(text: &str) -> Vec<String> {
    let token = Regex::new(r"[A-Za-z0-9_\-]{16,}").unwrap();
    token
        .find_iter(text)
        .map(|found| found.as_str())
        .filter(|token| {
            token.bytes().any(|b| b.is_ascii_alphabetic())
                && token.bytes().any(|b| b.is_ascii_digit())
                && !(token.len() == 40 && token.bytes().all(|b| b.is_ascii_hexdigit()))
                && ![SITE_API_KEY, SITE_PASSKEY, SITE_PASSWORD].contains(token)
                && !SITE_COOKIE.contains(token)
        })
        .map(str::to_owned)
        .collect()
}

/// Hosts of the response and its Listings' links that are not placeholders: a recording
/// from a real tracker keeps its host there, which must become `tracker.example`.
fn real_hosts(url: &Value, yields: &Value) -> Vec<String> {
    let listings = yields["listings"].as_array().cloned().unwrap_or_default();
    let urls = listings
        .iter()
        .flat_map(|listing| [&listing["link"], &listing["info_url"]])
        .chain([url])
        .filter_map(|url| Url::parse(url.as_str()?).ok());
    urls.filter_map(|url| url.host_str().map(str::to_owned))
        .filter(|host| host != "127.0.0.1" && !host.ends_with(".example"))
        .collect()
}

#[test]
fn every_built_in_script_yields_its_recorded_listings() {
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
            for found in real_hosts(&fixture["response"]["url"], &got) {
                failures.push(format!("{case}: names a real host: {found}"));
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
    let text = format!(
        r#"{{"link": "http://site/dl/1?passkey=PLACEHOLDER",
             "magnet": "magnet:?xt=urn:btih:2a58af6c349fb369fa5441618d12125cff47a7e2",
             "stub": "http://site/rss/{SITE_PASSKEY}", "name": "Dune.2021.1080p.BluRay.x264-PLUME",
             "marker": "⟦access:passkey⟧", "at": "2026-12-12T18:07:27Z"}}"#
    );
    assert_eq!(keys_in(&text), ["a3f9c2e81b7d4f6a9c0e2b5d8f1a4c7e"]);
}

/// The Stub sites each script is recorded against, by their Indexer `url` paths, and the
/// Access each needs.
const SITES: [(&str, &str, &[&str]); 5] = [
    ("public-json", "sites/public/", &[]),
    ("json-rpc-tracker", "sites/rpc", &["api_key"]),
    ("rss-passkey", "sites/rss/", &["passkey"]),
    ("json-cookie", "sites/cookie/", &["cookie"]),
    ("html-form", "sites/form/", &["username", "password"]),
];

/// The form site's sign-in: recorded as its own cases, as a fault there ends in `login`.
const FORM: &str = "html-form";

fn query(kind: Kind, name: &str, ids: ExternalIds) -> SearchQuery {
    SearchQuery {
        kind,
        name: name.to_owned(),
        year: None,
        ids,
        season: None,
        number: None,
        air_date: None,
        absolute: None,
    }
}

fn dune() -> SearchQuery {
    SearchQuery {
        year: Some(2021),
        ..query(
            Kind::Film,
            "Dune",
            ExternalIds {
                tmdb_id: Some(438_631),
                imdb_id: Some("tt1160419".to_owned()),
                tvdb_id: None,
            },
        )
    }
}

fn breaking_bad() -> SearchQuery {
    SearchQuery {
        season: Some(1),
        number: Some(3),
        ..query(
            Kind::Show,
            "Breaking Bad",
            ExternalIds {
                tmdb_id: Some(1396),
                imdb_id: Some("tt99090374".to_owned()),
                tvdb_id: Some(81189),
            },
        )
    }
}

/// Writes every script's fixtures from the Stub sites, through `indexer_response`'s
/// record, as an agent would for a new site:
/// `cargo test -p bowerbird-indexers --test fixtures -- --ignored`, then review the diff.
#[tokio::test]
#[ignore = "rewrites the recorded fixtures"]
async fn record_fixtures() {
    let downloads = tempfile::tempdir().unwrap();
    let stubs = Stubs::start(StubSettings {
        host: [127, 0, 0, 1].into(),
        tmdb_port: 0,
        torznab_port: 0,
        qbittorrent_port: 0,
        jellyfin_port: 0,
        radarr_port: 0,
        sonarr_port: 0,
        qbittorrent: QbittorrentStubSettings {
            downloads: downloads.path().to_owned(),
            min_duration: Duration::ZERO,
            max_duration: Duration::ZERO,
        },
        feed_every: Duration::from_secs(20),
        arr_files: None,
    })
    .await
    .unwrap();
    stubs.hold_feed(Duration::from_secs(3600));
    let bound = stubs.torznab.to_string();
    for (name, value) in [
        ("api_key", SITE_API_KEY),
        ("passkey", SITE_PASSKEY),
        ("cookie", SITE_COOKIE),
        ("username", SITE_USER),
        ("password", SITE_PASSWORD),
    ] {
        std::fs::write(downloads.path().join(name), value).unwrap();
    }

    let mut items = BTreeMap::new();
    for (script, path, access) in SITES {
        let faults: &[&str] = if script == FORM {
            &[
                "",
                "fault/signed-out/",
                "fault/reshaped/",
                "fault/empty/",
                "fault/expired/",
                "fault/second-factor/",
            ]
        } else {
            &["", "fault/signed-out/", "fault/reshaped/", "fault/empty/"]
        };
        for fault in faults {
            let id = if fault.is_empty() {
                script.to_owned()
            } else {
                format!("{script}-{}", &fault[6..fault.len() - 1])
            };
            let mut indexer = json!({
                "protocol": "script", "script": script,
                "url": format!("http://{bound}/{fault}{path}"),
                "max_pages": 1,
                "rate_limit": {"per_minute": 6000, "burst": 100},
            });
            for name in access {
                indexer["access"][*name] = json!({"file": downloads.path().join(name)});
            }
            let indexer: Indexer = serde_json::from_value(indexer).unwrap();
            items.insert(IndexerId::new(&id), indexer);
        }
    }
    let empty: BTreeMap<IndexerScriptId, IndexerScript> = BTreeMap::new();
    let indexers = Indexers::new(
        watch::channel(Arc::new(items.clone())).1,
        IndexerScripts::new(watch::channel(Arc::new(empty)).1),
        Arc::new(host()),
        HttpClient::new(&HttpSettings::default()).unwrap(),
    );
    let built = |id: &str| -> Arc<dyn IndexerProtocol> {
        let id = IndexerId::new(id);
        indexers.build_one(&id, &items[&id]).unwrap()
    };
    // `back` responses before the last.
    let keep_back = |id: &str, back: usize, case: &str| {
        let recent = indexers.responses().of(&IndexerId::new(id));
        let last = &recent[back];
        let fixture = json!({ "function": last.function, "response": last.response });
        let text = serde_json::to_string_pretty(&fixture)
            .unwrap()
            .replace(&bound, "127.0.0.1:7981");
        let script = SITES.iter().find(|(s, ..)| id.starts_with(s)).unwrap().0;
        let path = folder(script).join(format!("{case}.json"));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text + "\n").unwrap();
    };
    let keep = |id: &str, case: &str| keep_back(id, 0, case);

    for (script, ..) in SITES {
        let indexer = built(script);
        let first = indexer.feed_page(None).await.unwrap();
        keep(script, "feed");
        if script == FORM {
            // The sign-in before it: the form, then the redirect that signs in.
            keep_back(FORM, 2, "login-form");
            keep_back(FORM, 1, "login-signed-in");
        }
        if let Some(next) = &first.next {
            indexer.feed_page(Some(next)).await.unwrap();
            keep(script, "feed-page-2");
        }
        indexer.search(&dune()).await.unwrap();
        keep(script, "search-film");
        indexer.search(&breaking_bad()).await.unwrap();
        keep(script, "search-show");
        if script == FORM {
            continue;
        }
        for fault in ["signed-out", "reshaped", "empty"] {
            let id = format!("{script}-{fault}");
            let _ = built(&id).feed_page(None).await;
            keep(&id, &format!("feed-{fault}"));
        }
        let _ = built(&format!("{script}-reshaped")).search(&dune()).await;
        keep(&format!("{script}-reshaped"), "search-reshaped");
    }

    let id = |fault: &str| format!("{FORM}-{fault}");
    let _ = built(&id("signed-out")).feed_page(None).await;
    keep(&id("signed-out"), "login-wrong-password");
    let _ = built(&id("second-factor")).feed_page(None).await;
    keep(&id("second-factor"), "login-second-factor");
    let _ = built(&id("reshaped")).feed_page(None).await;
    keep(&id("reshaped"), "login-reshaped");
    let _ = built(&id("empty")).feed_page(None).await;
    keep(&id("empty"), "feed-empty");
    // The first session ends after one page: the next poll meets the sign-in redirect,
    // signs in again (two Site requests) and reads its page.
    let expired = built(&id("expired"));
    expired.feed_page(None).await.unwrap();
    expired.feed_page(None).await.unwrap();
    keep_back(&id("expired"), 3, "feed-signed-out");
}
