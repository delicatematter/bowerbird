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
//! `BOWERBIRD_WRITE_FIXTURES=1 cargo test -p bowerbird-indexers --test main fixtures`, and read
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
                failures.push(format!("{case}: names a host not the adapter's: {found}"));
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
fn torznab_asks_by_what_the_site_said_it_knows() {
    let ask = |query, variables| asked("torznab", "search_request", query, variables).0;
    assert_eq!(
        ask(film(), json!({ "path": "api/v1", "film_by": "IMDb id" })),
        "/api/v1 cat=2000 extended=1 imdbid=tt0000003 limit=100 offset=0 t=movie"
    );
    assert_eq!(
        ask(film(), json!({ "film_by": "TMDB id" })),
        "/api cat=2000 extended=1 limit=100 offset=0 t=movie tmdbid=900001"
    );
    assert_eq!(
        ask(film(), json!({})),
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

#[test]
fn arcadia_asks_by_name_alone_with_the_key_in_its_header() {
    let ask = |query| asked("arcadia", "search_request", query, json!({}));
    let (url, request) = ask(film());
    assert_eq!(
        url,
        "/api/search/torrents/lite order_by_column=torrent_created_at order_by_direction=desc \
         page=1 page_size=50 title_group_content_type[]=movie \
         title_group_include_empty_groups=false title_group_name=Junbip"
    );
    assert_eq!(request["headers"]["api-key"], "⟦access:api_key⟧");
    let (url, request) = ask(episode());
    assert!(url.contains("[]=tv_show"), "{url}");
    assert!(url.ends_with("title_group_name=Junbip"), "{url}");
    // The site ignores a list whose brackets are encoded, and would answer with every kind.
    let sent = request["url"].as_str().unwrap();
    assert!(sent.contains("title_group_content_type[]="), "{sent}");
}

#[test]
fn btn_asks_by_the_names_the_site_gives_episodes_and_seasons() {
    let query = |more: Value| {
        let mut query =
            json!({ "kind": "show", "name": "The Glass Orchard", "ids": { "tvdb_id": 900101 } });
        (query.as_object_mut().unwrap()).extend(more.as_object().unwrap().clone());
        query
    };
    let episodes = json!({ "offset": 0, "episodes": true });
    let cases = [
        (
            "an episode",
            query(json!({ "season": 2, "number": 5 })),
            json!({ "tvdb": "900101", "category": "Episode", "name": "S02%05%" }),
        ),
        (
            "a daily show's episode",
            query(json!({ "air_date": "2026-12-11" })),
            json!({ "tvdb": "900101", "category": "Episode", "name": "2026.12.11%" }),
        ),
        (
            "a season's packs",
            query(json!({ "season": 2 })),
            json!({ "tvdb": "900101", "category": "Season", "name": "Season 2%" }),
        ),
        (
            "a season's episodes, once its packs ran out",
            query(json!({ "season": 2, "next": episodes })),
            json!({ "tvdb": "900101", "category": "Episode", "name": "S02E%" }),
        ),
        (
            "a show with no TVDB id",
            query(json!({ "ids": { "imdb_id": "tt0000042" } })),
            json!({ "search": "The%Glass%Orchard" }),
        ),
    ];
    for (case, query, filter) in cases {
        let (_, request) = asked("btn", "search_request", query, json!({}));
        assert_eq!(
            request["json"]["params"],
            json!(["⟦access:api_key⟧", filter, 100, 0]),
            "{case}"
        );
    }
    let episode = query(json!({ "season": 2, "number": 5 }));
    let (_, request) = asked("btn", "search_request", episode, json!({}));
    assert_eq!(
        request["terms"],
        "category=Episode name=S02%05% tvdb=900101"
    );
    let next = json!({ "next": { "offset": 100, "episodes": false } });
    let (_, request) = asked("btn", "feed_request", next, json!({}));
    assert_eq!(
        request["json"]["params"],
        json!(["⟦access:api_key⟧", {}, 100, 100])
    );
}

/// A page lists each title with its old torrents too. One older than the page reaches comes with
/// the page it belongs to, so no poll stops at it early and none is lost.
#[test]
fn a_grouped_feed_keeps_an_old_torrent_for_its_own_page() {
    let host = host();
    let read = |id: &str, case: &str| -> (Value, Value) {
        let adapter = &shipped()[&AdapterId::new(id)];
        let path = folder(id).join(format!("{case}.json"));
        let fixture: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let got = yields(&host, adapter, &fixture);
        (fixture["response"]["state"]["older"].clone(), got)
    };
    let ids = |listings: &Value| -> Vec<i64> {
        let listings = listings.as_array().unwrap().iter();
        listings
            .map(|one| one["site_id"].as_i64().unwrap())
            .collect()
    };
    let (_, first) = read("arcadia", "feed");
    assert_eq!(ids(&first["listings"]), [402]);
    assert_eq!(ids(&first["next"]["older"]), [401, 310]);
    let (older, last) = read("arcadia", "feed-last-page");
    assert_eq!(older, first["next"]["older"]);
    assert_eq!(ids(&last["listings"]), [401, 390, 310, 120]);
    assert_eq!(last["next"], Value::Null);
    let (_, first) = read("animebytes", "feed");
    assert_eq!(ids(&first["listings"]), [4006, 4005]);
    assert_eq!(ids(&first["next"]["older"]), [4001]);
    let (older, last) = read("animebytes", "feed-last-page");
    assert_eq!(older, first["next"]["older"]);
    assert_eq!(ids(&last["listings"]), [4004, 4001, 3003]);
}

/// A site answers a path it does not serve with its own web page, so a wrong `url` reads so.
#[test]
fn an_arcadia_web_page_reads_as_not_json() {
    let adapter = &shipped()[&AdapterId::new("arcadia")];
    let path = folder("arcadia").join("search.json");
    let mut fixture: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    fixture["response"]["body"] = json!("<!DOCTYPE html><html><body></body></html>");
    let got = yields(&host(), adapter, &fixture);
    let message = got["error"]["message"].as_str().unwrap();
    assert!(message.contains("not JSON"), "{message}");
}

/// The Site request's `json`, its keys left out.
fn body(request: &Value, keys: &[&str]) -> Value {
    let mut body = request["json"].clone();
    let fields = body.as_object_mut().unwrap();
    for key in keys {
        let marker = json!(format!("⟦access:{key}⟧"));
        assert_eq!(fields.remove(*key), Some(marker), "{key}");
    }
    body
}

fn on(air_date: &str) -> Value {
    json!({
        "kind": "show", "name": "Junbip", "ids": { "tvdb_id": 900010 }, "air_date": air_date,
    })
}

#[test]
fn bhd_asks_for_a_film_by_id_and_a_show_by_name() {
    let ask = |query| asked("bhd", "search_request", query, json!({})).1;
    let sorted = |mut filter: Value| {
        let rest = json!({ "action": "search", "sort": "created_at", "order": "desc", "page": 1 });
        (filter.as_object_mut().unwrap()).extend(rest.as_object().unwrap().clone());
        filter
    };
    let request = ask(film());
    assert_eq!(
        request["url"],
        "https://tracker.example/api/torrents/⟦access:api_key⟧"
    );
    assert_eq!(request["json"], sorted(json!({ "imdb_id": "tt0000003" })));
    let mut unknown = film();
    unknown["ids"] = json!({});
    assert_eq!(
        ask(unknown)["json"],
        sorted(json!({ "search": "Junbip 2021" }))
    );
    assert_eq!(
        ask(episode())["json"],
        sorted(json!({ "search": "Junbip S01E07" }))
    );
}

#[test]
fn ptp_asks_for_a_film_by_id_or_by_name_and_year() {
    let ask = |query| asked("ptp", "search_request", query, json!({}));
    let asks = |words: &str| {
        format!(
            "/torrents.php action=advanced grouping=0 json=noredirect order_by=timeadded \
             order_way=desc page=1 searchstr={words}"
        )
    };
    let (url, request) = ask(film());
    assert_eq!(url, asks("tt0000003"));
    assert_eq!(request["headers"]["ApiUser"], "⟦access:api_user⟧");
    assert_eq!(request["headers"]["ApiKey"], "⟦access:api_key⟧");
    let mut unknown = film();
    unknown["ids"] = json!({});
    assert_eq!(ask(unknown).0, asks("Junbip year=2021"));
}

#[test]
fn hdbits_asks_by_id_with_the_season_and_episode() {
    let ask = |query| {
        let (_, request) = asked("hdbits", "search_request", query, json!({}));
        let mut body = body(&request, &["username", "passkey"]);
        let fields = body.as_object_mut().unwrap();
        assert_eq!(fields.remove("limit"), Some(json!(100)));
        assert_eq!(fields.remove("page"), Some(json!(0)));
        body
    };
    assert_eq!(
        ask(film()),
        json!({ "category": [1, 3], "imdb": { "id": 3 } })
    );
    assert_eq!(
        ask(episode()),
        json!({ "category": [2, 3], "tvdb": { "id": 900010, "season": 1, "episode": 7 } })
    );
    assert_eq!(
        ask(on("2026-12-11")),
        json!({ "category": [2, 3], "tvdb": { "id": 900010 }, "search": "2026 12 11" })
    );
    let mut unknown = episode();
    unknown["ids"] = json!({});
    assert_eq!(
        ask(unknown),
        json!({ "category": [2, 3], "search": "Junbip S01E07" })
    );
}

#[test]
fn nebulance_asks_by_the_shows_name_and_tag() {
    let ask = |function, input| asked("nebulance", function, input, json!({})).0;
    let first = "/api.php action=search age=>0 api_key=⟦access:api_key:pct⟧";
    assert_eq!(
        ask("search_request", episode()),
        format!("{first} per_page=100 release=Junbip S01E07")
    );
    // The page after the first is 1, whether the site counts from 0 or from 1.
    assert_eq!(
        ask("feed_request", json!({ "next": 1 })),
        format!("{first} page=1 per_page=100")
    );
}

#[test]
fn animebytes_asks_by_title_alone() {
    let (url, request) = asked("animebytes", "search_request", episode(), json!({}));
    let kinds = [
        "bd_special",
        "dvd_special",
        "ona",
        "ova",
        "tv_series",
        "tv_special",
    ]
    .map(|kind| format!("anime[{kind}]=1 "))
    .concat();
    assert_eq!(
        url,
        format!(
            "/scrape.php {kinds}hentai=0 limit=25 page=1 search_type=title searchstr=Junbip \
             sort=grouptime torrent_pass=⟦access:passkey:pct⟧ type=anime \
             username=⟦access:username:pct⟧ way=desc"
        )
    );
    assert_eq!(request["terms"], "Junbip");
    let (url, _) = asked("animebytes", "search_request", film(), json!({}));
    assert!(
        url.starts_with("/scrape.php anime[movie]=1 hentai"),
        "{url}"
    );
}

/// These sites give no count of pages, so a full page is what says there is another.
#[test]
fn a_full_page_asks_for_the_next() {
    for (id, list, full) in [
        ("hdbits", "data", 100),
        ("nebulance", "items", 100),
        ("ptp", "Movies", 50),
    ] {
        let adapter = &shipped()[&AdapterId::new(id)];
        let text = std::fs::read_to_string(folder(id).join("feed.json")).unwrap();
        let mut fixture: Value = serde_json::from_str(&text).unwrap();
        let page = fixture["response"]["state"].as_i64().unwrap();
        let mut answer: Value =
            serde_json::from_str(fixture["response"]["body"].as_str().unwrap()).unwrap();
        for (rows, next) in [(full, json!(page + 1)), (full - 1, Value::Null)] {
            answer[list] = json!(vec![answer[list][0].clone(); rows]);
            fixture["response"]["body"] = json!(answer.to_string());
            assert_eq!(
                yields(&host(), adapter, &fixture)["next"],
                next,
                "{id}: {rows}"
            );
        }
    }
}
