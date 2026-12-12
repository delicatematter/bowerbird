//! The Stub sites over HTTP: a Feed page, the next page, a search, a link fetch and a
//! refused key, for each.
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]

use std::path::Path;
use std::time::Duration;

use bowerbird_stubs::{QbittorrentStubSettings, SITE_API_KEY, SITE_PASSKEY, StubSettings, Stubs};
use reqwest::StatusCode;
use serde_json::{Value, json};

struct Site {
    _downloads: tempfile::TempDir,
    stubs: Stubs,
    http: reqwest::Client,
}

impl Site {
    async fn start() -> Self {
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
        // An hour of Feed, held so a Release published between two pages does not shift
        // the second.
        stubs.hold_feed(Duration::from_secs(3600));
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();
        Self {
            _downloads: downloads,
            stubs,
            http,
        }
    }

    fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.stubs.torznab)
    }

    async fn get(&self, path: &str) -> reqwest::Response {
        self.fetch(&self.url(path)).await
    }

    async fn fetch(&self, url: &str) -> reqwest::Response {
        self.http.get(url).send().await.unwrap()
    }

    async fn text(&self, path: impl AsRef<str>) -> String {
        self.get(path.as_ref()).await.text().await.unwrap()
    }

    async fn json(&self, path: &str) -> Value {
        let response = self.get(path).await;
        assert_eq!(response.status(), StatusCode::OK, "{path}");
        response.json().await.unwrap()
    }

    async fn rpc_at(&self, path: &str, params: Value) -> Value {
        let body = json!({"jsonrpc": "2.0", "id": 7, "method": "getTorrents", "params": params});
        let response = self.http.post(self.url(path)).json(&body).send().await;
        response.unwrap().json().await.unwrap()
    }

    async fn rpc(&self, params: Value) -> Value {
        self.rpc_at("/sites/rpc", params).await
    }
}

/// Where a link's redirect goes, checked to be the magnet.
async fn magnet_of(site: &Site, url: &str) -> String {
    let response = site.fetch(url).await;
    assert_eq!(response.status(), StatusCode::FOUND, "{url}");
    let location = response.headers()["location"].to_str().unwrap().to_owned();
    assert!(location.starts_with("magnet:?xt=urn:btih:"), "{location}");
    location
}

fn rpc_torrents(answer: &Value) -> Vec<&Value> {
    let mut torrents: Vec<&Value> = answer["result"]["torrents"]
        .as_object()
        .unwrap()
        .values()
        .collect();
    // An object keyed by id keeps no order: newest first is by `Time`.
    torrents
        .sort_by_key(|t| std::cmp::Reverse(t["Time"].as_str().unwrap().parse::<i64>().unwrap()));
    torrents
}

fn names<'a>(torrents: impl IntoIterator<Item = &'a Value>, key: &str) -> Vec<String> {
    (torrents.into_iter())
        .map(|t| t[key].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
async fn rpc_pages_the_feed_searches_fetches_and_refuses_a_bad_key() {
    let site = Site::start().await;
    let first = site.rpc(json!([SITE_API_KEY, {}, 5, 0])).await;
    let second = site.rpc(json!([SITE_API_KEY, {}, 5, 5])).await;
    let total: usize = first["result"]["results"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(total, 181, "one every 20 s for an hour");
    let (first, second) = (rpc_torrents(&first), rpc_torrents(&second));
    assert_eq!((first.len(), second.len()), (5, 5));
    let time = |t: &Value| t["Time"].as_str().unwrap().parse::<i64>().unwrap();
    assert!(
        time(first[4]) >= time(second[0]),
        "newest first across pages"
    );
    assert!(
        first[0]["ReleaseName"].as_str().unwrap().contains("-FEED"),
        "{first:?}"
    );

    let filter = json!({"tvdb": 81189, "name": "S01E03", "category": "Episode"});
    let found = site.rpc(json!([SITE_API_KEY, filter, 10, 0])).await;
    let found = names(rpc_torrents(&found), "ReleaseName");
    assert!(
        found.contains(&"Breaking.Bad.S01E03.1080p.WEB-DL.DDP5.1.H.264-TWIG".to_owned()),
        "{found:?}"
    );

    let link = first[0]["DownloadURL"].as_str().unwrap();
    assert!(link.contains(SITE_API_KEY), "{link}");
    magnet_of(&site, link).await;
    let wrong = link.replace(SITE_API_KEY, "wrong");
    assert_eq!(site.fetch(&wrong).await.status(), StatusCode::FORBIDDEN);

    let refused = site.rpc(json!(["wrong", {}, 5, 0])).await;
    assert_eq!(refused["error"]["code"], -32001, "{refused}");
    assert_eq!(refused["id"], 7);
    let signed_out = site
        .rpc_at(
            "/fault/signed-out/sites/rpc",
            json!([SITE_API_KEY, {}, 5, 0]),
        )
        .await;
    assert_eq!(signed_out["error"]["code"], -32001, "{signed_out}");
}

#[tokio::test]
async fn rss_serves_its_feed_and_search_and_refuses_a_bad_passkey_with_a_page() {
    let site = Site::start().await;
    let feed = site.get(&format!("/sites/rss/{SITE_PASSKEY}")).await;
    assert_eq!(feed.status(), StatusCode::OK);
    let feed = feed.text().await.unwrap();
    assert_eq!(feed.matches("<item>").count(), 50, "one page");
    let link = feed
        .split("<link>")
        .nth(1)
        .and_then(|rest| rest.split("</link>").next())
        .unwrap();
    assert!(link.contains(SITE_PASSKEY), "{link}");
    magnet_of(&site, link).await;

    let page = |n: u32| format!("/sites/rss/search?passkey={SITE_PASSKEY}&page={n}");
    let first = site.json(&page(1)).await;
    let second = site.json(&page(2)).await;
    let (first, second) = (first.as_array().unwrap(), second.as_array().unwrap());
    assert_eq!((first.len(), second.len()), (25, 25));
    assert!(first[24]["added"].as_str() >= second[0]["added"].as_str());
    assert_ne!(first[0]["id"], second[0]["id"]);

    let found = site
        .json(&format!(
            "/sites/rss/search?passkey={SITE_PASSKEY}&q=Dune+2021&cat=movies"
        ))
        .await;
    let found = names(found.as_array().unwrap(), "name");
    assert_eq!(found[2], "Dune.2021.1080p.BluRay.x264-PLUME", "{found:?}");
    let id = &first[0]["id"];
    magnet_of(
        &site,
        &site.url(&format!("/sites/rss/download/{id}/{SITE_PASSKEY}")),
    )
    .await;

    for path in [
        "/sites/rss/wrong".to_owned(),
        "/sites/rss/search?passkey=wrong".to_owned(),
        format!("/sites/rss/download/{id}/wrong"),
        format!("/fault/signed-out/sites/rss/{SITE_PASSKEY}"),
    ] {
        let refused = site.get(&path).await;
        assert_eq!(refused.status(), StatusCode::OK, "{path}");
        let html = refused.text().await.unwrap();
        assert!(html.contains("Invalid passkey"), "{path}: {html}");
    }
}

#[tokio::test]
async fn public_pages_the_feed_searches_and_links_magnets() {
    let site = Site::start().await;
    let first = site.json("/sites/public/torrents?limit=5").await;
    let second = site.json("/sites/public/torrents?limit=5&page=2").await;
    let list = |answer: &Value| answer["data"]["torrents"].as_array().unwrap().clone();
    let (first, second) = (list(&first), list(&second));
    assert_eq!((first.len(), second.len()), (5, 5));
    let time = |t: &Value| t["uploaded_unix"].as_i64().unwrap();
    assert!(time(&first[4]) >= time(&second[0]));
    assert!(first[0]["magnet"].as_str().unwrap().starts_with("magnet:?"));

    let found = site
        .json("/sites/public/torrents?imdb=tt1160419&type=movie")
        .await;
    let found = names(&list(&found), "title");
    assert_eq!(found[2], "Dune.2021.1080p.BluRay.x264-PLUME", "{found:?}");
    let magnet = magnet_of(&site, first[0]["torrent_url"].as_str().unwrap()).await;
    assert_eq!(magnet, first[0]["magnet"].as_str().unwrap());

    let walled = site.get("/fault/signed-out/sites/public/torrents").await;
    assert_eq!(walled.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn faults_empty_reshape_and_name_themselves() {
    let site = Site::start().await;
    let empty = site
        .rpc_at("/fault/empty/sites/rpc", json!([SITE_API_KEY, {}, 5, 0]))
        .await;
    assert_eq!(empty["result"], json!({"results": "0", "torrents": {}}));
    let reshaped = site
        .json("/fault/reshaped/sites/public/torrents?limit=1")
        .await;
    assert!(reshaped["data"]["torrents"].is_null(), "{reshaped}");
    assert!(
        reshaped["data"]["items"][0]["size"].is_string(),
        "{reshaped}"
    );
    let slow = site
        .json("/fault/slow-0/sites/public/torrents?limit=1")
        .await;
    assert_eq!(slow["data"]["torrents"].as_array().unwrap().len(), 1);
    let unknown = site.get("/fault/sulking/sites/public/torrents").await;
    assert_eq!(unknown.status(), StatusCode::NOT_FOUND);
}

/// Writes `fixtures/sites/`: `cargo test -p bowerbird-stubs --test sites -- --ignored`.
#[tokio::test]
#[ignore = "rewrites the recorded fixtures"]
async fn record_fixtures() {
    let site = Site::start().await;
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/sites");
    let bound = site.stubs.torznab.to_string();
    let write = |name: &str, body: String| {
        let path = folder.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        // The Playground's address, so a recording does not change with the port.
        std::fs::write(path, body.replace(&bound, "127.0.0.1:7981")).unwrap();
    };
    let pretty = |value: Value| serde_json::to_string_pretty(&value).unwrap() + "\n";
    // The out-today film's first Release joins the Feed once it is searched for.
    site.json("/sites/public/torrents?query=Kestrel+Point")
        .await;

    let rpc = |params| site.rpc(params);
    write(
        "rpc/feed.json",
        pretty(rpc(json!([SITE_API_KEY, {}, 5, 0])).await),
    );
    write(
        "rpc/feed-page-2.json",
        pretty(rpc(json!([SITE_API_KEY, {}, 5, 5])).await),
    );
    let filter = json!({"tvdb": 81189, "name": "S01E03", "category": "Episode"});
    write(
        "rpc/search.json",
        pretty(rpc(json!([SITE_API_KEY, filter, 10, 0])).await),
    );
    write(
        "rpc/bad-key.json",
        pretty(rpc(json!(["wrong", {}, 5, 0])).await),
    );

    write(
        "rss/feed.xml",
        site.text(format!("/sites/rss/{SITE_PASSKEY}")).await,
    );
    let search = format!("/sites/rss/search?passkey={SITE_PASSKEY}&q=Dune+2021&cat=movies");
    write("rss/search.json", pretty(site.json(&search).await));
    let browse = format!("/sites/rss/search?passkey={SITE_PASSKEY}&page=2");
    write("rss/browse-page-2.json", pretty(site.json(&browse).await));
    write(
        "rss/bad-passkey.html",
        site.text("/sites/rss/wrong".to_owned()).await,
    );

    write(
        "public/feed.json",
        pretty(site.json("/sites/public/torrents?limit=5").await),
    );
    let page = "/sites/public/torrents?limit=5&page=2";
    write("public/feed-page-2.json", pretty(site.json(page).await));
    let search = "/sites/public/torrents?imdb=tt1160419&type=movie";
    write("public/search.json", pretty(site.json(search).await));
    let walled = "/fault/signed-out/sites/public/torrents".to_owned();
    write("public/signed-out.html", site.text(walled).await);
}
