//! Adapters through the protocol the engine calls, against a small site of our own.
#![allow(clippy::unwrap_used, reason = "test helpers; a failure should be loud")]

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::Router;
use axum::extract::{Query, Request, State};
use axum::http::{HeaderMap, StatusCode};
use axum::middleware::{self, Next};
use axum::response::Response;
use axum::routing::get;
use bowerbird_core::id::UserId;
use bowerbird_core::id::{AdapterId, IndexerId, ReleaseId};
use bowerbird_core::plugin::{DropReason, FailingCause, FetchedLink, IndexerProtocol, SearchQuery};
use bowerbird_core::prometheus::PrometheusRecorder;
use bowerbird_core::store::Store;
use bowerbird_core::want::NotSearched;
use bowerbird_core::words::UNAUTHORIZED;
use bowerbird_core::{
    Access, CallContext, Caller, DownloadLink, ErrorKind, EventBus, ExternalIds, Kind,
    OperationError, Registry, SecretMarker,
};
use bowerbird_http::HttpClient;
use bowerbird_indexers::script::{ScriptHost, ScriptLimits};
use bowerbird_indexers::{
    Adapter, Adapters, Contract, Hosts, Indexers, Listing, SiteText, TABLES, Tracker,
};
use bowerbird_secrets::{Plaintext, SecretName};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::sync::watch;
use url::Url;

const KEY: &str = "s3cret+key/=";

/// An Adapter for a public JSON site, configured in every [`Run`].
const PUBLIC_JSON: &str = include_str!("public-json.adapter.yaml");

/// What the site was asked: path and query, and the `x-api-key` header.
type Asked = Arc<Mutex<Vec<(String, BTreeMap<String, String>, Option<String>)>>>;

/// How many requests the site heard, counting those `Asked` leaves out, such as the form
/// page.
type Arrived = Arc<AtomicUsize>;

/// Two pages of newest Releases and a search, in the shape `public-json` reads; `/keyed`
/// wants the key and echoes it everywhere a site might.
async fn site() -> (String, Asked, Arrived) {
    let asked = Asked::default();
    let arrived = Arrived::default();
    let app = Router::new()
        .route("/torrents", get(torrents))
        .route("/api/latest", get(torrents))
        .route("/keyed", get(keyed))
        .route("/api", get(torznab))
        .route("/hop/{to}", get(hop))
        .route("/file", get(file))
        .route("/linked", get(linked))
        .route("/signed", get(signed))
        .route("/members", get(MEMBERS))
        .route("/token", get(token_form).post(token_sign_in))
        .route("/echo", get(echo).post(echo))
        .route("/busy", get(busy))
        .route("/down", get(down).post(down))
        .route("/status/{code}", get(status).post(status))
        .route("/no_wait", get(no_wait))
        .route("/challenge", get(cloudflare).post(cloudflare))
        .with_state(Arc::clone(&asked))
        .layer(middleware::from_fn_with_state(Arc::clone(&arrived), arrive));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await });
    (url, asked, arrived)
}

async fn arrive(State(arrived): State<Arrived>, request: Request, next: Next) -> Response {
    arrived.fetch_add(1, Ordering::SeqCst);
    next.run(request).await
}

type Asking = (State<Asked>, HeaderMap, Query<BTreeMap<String, String>>);

fn record(path: &str, (State(asked), headers, Query(query)): Asking) -> BTreeMap<String, String> {
    let key = headers
        .get("x-api-key")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    asked
        .lock()
        .unwrap()
        .push((path.to_owned(), query.clone(), key));
    query
}

async fn torrents(
    state: State<Asked>,
    headers: HeaderMap,
    query: Query<BTreeMap<String, String>>,
) -> axum::Json<Value> {
    let query = record("torrents", (state, headers, query));
    let page: u32 = query.get("page").and_then(|p| p.parse().ok()).unwrap_or(1);
    let rows = if query.contains_key("query") {
        // Always a next page, as an Adapter that asks for more would see.
        return axum::Json(json!({"data": {"count": 1000, "page": page, "limit": 1,
            "torrents": [row(1003, "Mecanajje.S02E05.1080p.WEB-DL-GRP", 1_733_510_620)]}}));
    } else if page == 1 {
        vec![
            row(1003, "Mecanajje.S02E05.1080p.WEB-DL-GRP", 1_733_510_620),
            row(1002, "The.Vuxmor.1999.2160p.UHD.BluRay-GRP", 1_733_500_000),
        ]
    } else {
        vec![row(1001, "Arrival.2016.1080p.BluRay-GRP", 1_733_400_000)]
    };
    axum::Json(json!({"data": {"count": 3, "page": page, "limit": 2, "torrents": rows}}))
}

/// A Release link's redirect: to a public or an internal host name for this same server, a
/// magnet, or the torrent file here.
async fn hop(
    state: State<Asked>,
    headers: HeaderMap,
    axum::extract::Path(to): axum::extract::Path<String>,
) -> (StatusCode, [(&'static str, String); 1]) {
    let port = headers["host"]
        .to_str()
        .unwrap()
        .rsplit(':')
        .next()
        .unwrap()
        .to_owned();
    record(
        &format!("hop {to}"),
        (state, headers, Query(BTreeMap::new())),
    );
    let location = match to.as_str() {
        "away" => format!("http://files.example:{port}/file"),
        "inside" => format!("http://nas.example:{port}/file"),
        "magnet" => "magnet:?xt=urn:btih:0000000000000000000000000000000000000001".to_owned(),
        "two" => format!("magnet:?xt=urn:btih:{:040}&xt=urn:btih:{:040}", 1, 2),
        _ => "/file".to_owned(),
    };
    (StatusCode::FOUND, [("location", location)])
}

/// The link of a torrent file, a key in it.
async fn linked(headers: HeaderMap) -> String {
    let host = headers["host"].to_str().unwrap();
    format!("http://{host}/file?passkey=0f3a9c27b1d8")
}

async fn file(state: State<Asked>, headers: HeaderMap) -> &'static str {
    record("file", (state, headers, Query(BTreeMap::new())));
    "d8:announce0:e"
}

/// Records the Cookie header where the others record `x-api-key`.
async fn signed(State(asked): State<Asked>, headers: HeaderMap) -> &'static str {
    let cookie = headers
        .get("cookie")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let entry = ("signed".to_owned(), BTreeMap::new(), cookie);
    asked.lock().unwrap().push(entry);
    "[]"
}

/// A page that writes a marker of its own, sets a cookie and has a lot to say.
async fn echo() -> ([(&'static str, &'static str); 1], String) {
    (
        [("set-cookie", "sid=made-up-session; Path=/")],
        format!("⟦access:username⟧ {}", "words ".repeat(1_000)),
    )
}

/// A Torznab server that finds films and shows by id, with nothing to list.
async fn torznab(asking: Asking) -> &'static str {
    if record("api", asking)["t"] == "caps" {
        r#"<caps><searching><movie-search available="yes" supportedParams="q,imdbid"/>
            <tv-search available="yes" supportedParams="q,season,ep,tvdbid"/></searching></caps>"#
    } else {
        r#"<rss version="2.0"><channel></channel></rss>"#
    }
}

async fn no_wait() -> (StatusCode, [(&'static str, &'static str); 1]) {
    (StatusCode::TOO_MANY_REQUESTS, [("retry-after", "0")])
}

async fn busy() -> (StatusCode, [(&'static str, &'static str); 1]) {
    (StatusCode::TOO_MANY_REQUESTS, [("retry-after", "120")])
}

async fn down() -> (StatusCode, &'static str) {
    (StatusCode::SERVICE_UNAVAILABLE, "down for maintenance")
}

/// An error page with the status its path names.
async fn status(axum::extract::Path(code): axum::extract::Path<u16>) -> (StatusCode, &'static str) {
    (StatusCode::from_u16(code).unwrap(), "<html>an error</html>")
}

/// A Cloudflare challenge page, as it answers a robot.
async fn cloudflare() -> (StatusCode, [(&'static str, &'static str); 1], &'static str) {
    (
        StatusCode::FORBIDDEN,
        [("cf-mitigated", "challenge")],
        "<html>Just a moment...</html>",
    )
}

/// A form token the site also sets as a cookie.
const TOKEN: &str = "f00dfeed0123456789";

async fn token_form() -> ([(&'static str, String); 1], String) {
    (
        [("set-cookie", format!("fk={TOKEN}; Path=/"))],
        format!(r#"<form action="token"><input name="fk" value="{TOKEN}"></form>"#),
    )
}

async fn token_sign_in(
    State(asked): State<Asked>,
    headers: HeaderMap,
    body: String,
) -> ([(&'static str, &'static str); 1], &'static str) {
    let cookie = headers
        .get("cookie")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let form: BTreeMap<String, String> = url::form_urlencoded::parse(body.as_bytes())
        .into_owned()
        .collect();
    asked
        .lock()
        .unwrap()
        .push(("token".to_owned(), form, cookie));
    ([("set-cookie", "sid=signed-in-session; Path=/")], "")
}

async fn keyed(
    state: State<Asked>,
    headers: HeaderMap,
    query: Query<BTreeMap<String, String>>,
) -> (StatusCode, HeaderMap, String) {
    let key = headers
        .get("x-api-key")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let (_, port) = headers["host"].to_str().unwrap().rsplit_once(':').unwrap();
    let link = format!("http://HOST:{port}/dl/1?passkey={}", urlencode(KEY));
    let query = record("keyed", (state, headers, query));
    if key.as_deref() != Some(KEY) || query.get("apikey").map(String::as_str) != Some(KEY) {
        return (
            StatusCode::UNAUTHORIZED,
            HeaderMap::new(),
            "who are you".to_owned(),
        );
    }
    let mut echo = HeaderMap::new();
    echo.insert("x-echo", KEY.parse().unwrap());
    let body = json!({ "you": KEY, "link": link });
    (StatusCode::OK, echo, body.to_string())
}

fn urlencode(text: &str) -> String {
    url::form_urlencoded::byte_serialize(text.as_bytes()).collect()
}

fn row(id: u64, title: &str, uploaded: i64) -> Value {
    json!({
        "id": id, "title": title, "magnet": format!("magnet:?xt=urn:btih:{id:040}"),
        "size_bytes": 1_503_238_554_u64, "seeds": 12, "peers": 15, "uploaded_unix": uploaded,
        "type": "tv",
    })
}

struct Run {
    indexers: Arc<Indexers>,
    url: String,
    bus: EventBus,
    asked: Asked,
    arrived: Arrived,
    _dir: TempDir,
}

impl Run {
    async fn new(adapters: &[(&str, &str)]) -> Self {
        Self::paced(adapters, json!({"calls": "6000/m", "at_once": 100})).await
    }

    /// Every Indexer under `rate_limit`.
    async fn paced(adapters: &[(&str, &str)], rate_limit: Value) -> Self {
        let (url, asked, arrived) = site().await;
        let (dir, secrets) = bowerbird_secrets::testing::secrets();
        for (name, value) in [
            ("key", KEY),
            ("tracker.draft.key", KEY),
            ("username", "ada"),
            ("password", "correct horse"),
        ] {
            let name = SecretName::try_new(name).unwrap();
            let value = Plaintext::new(value.to_owned());
            secrets.set(name, value).await.unwrap();
        }
        let secret = |name: &str| json!(name);
        let mut host = ScriptHost::new(ScriptLimits::default());
        bowerbird_indexers::register_host_functions(host.engine_mut());
        let configured: BTreeMap<AdapterId, Adapter> = [("public-json", PUBLIC_JSON)]
            .iter()
            .chain(adapters)
            .map(|(id, yaml)| (AdapterId::new(*id), serde_saphyr::from_str(yaml).unwrap()))
            .collect();
        let adapters = Adapters::new(watch::channel(Arc::new(configured)).1);
        let mut indexers = BTreeMap::new();
        let keyed = json!({ "api_key": secret("key") });
        let form = json!({ "username": secret("username"), "password": secret("password") });
        for (id, adapter, access) in [
            ("public", "public-json", &keyed),
            ("keyed", "keyed", &keyed),
            ("other", "other", &keyed),
            ("challenged", "other", &form),
            ("tokened", "token", &form),
        ] {
            let mut item = json!({
                "adapter": adapter,
                "url": url,
                "pages_per_search": 2,
                "rate_limit": rate_limit.clone(),
            });
            (item.as_object_mut().unwrap()).extend(access.as_object().unwrap().clone());
            let indexer: Tracker = serde_json::from_value(item).unwrap();
            indexers.insert(IndexerId::new(id), indexer);
        }
        let http = HttpClient::with_names(&[
            ("files.example", &["9.9.9.9".parse().unwrap()]),
            ("nas.example", &["fd12::20".parse().unwrap()]),
        ])
        .unwrap();
        let indexers = Arc::new(Indexers::new(
            watch::channel(Arc::new(indexers)).1,
            adapters,
            Arc::new(host),
            http,
            secrets,
            Store::open(dir.path().join("bowerbird.db"), &[TABLES]).unwrap(),
            Arc::new(|| None),
        ));
        Self {
            indexers,
            url,
            bus: EventBus::default(),
            asked,
            arrived,
            _dir: dir,
        }
    }

    /// Calls operation `name` as a signed-in person.
    async fn call(&self, name: &str, input: Value) -> Result<Value, OperationError> {
        let mut registry = Registry::default();
        bowerbird_indexers::register(
            &mut registry,
            &self.indexers,
            &self.bus,
            10,
            Arc::new(|_| Box::pin(async {})),
            bowerbird_settings::config::no_source(),
        )
        .unwrap();
        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        registry.call(context, name, input).await
    }

    fn indexer(&self, id: &str) -> Arc<dyn IndexerProtocol> {
        let id = IndexerId::new(id);
        let indexer = self.indexers.get(&id).unwrap();
        Arc::new(self.indexers.adapter_indexer(&id, &indexer).unwrap())
    }

    fn asked(&self) -> Vec<String> {
        self.asked
            .lock()
            .unwrap()
            .iter()
            .map(|(path, query, _)| format!("{path} {query:?}"))
            .collect()
    }
}

fn mecanajje() -> SearchQuery {
    SearchQuery {
        kind: Kind::Show,
        name: "Mecanajje".to_owned(),
        year: Some(2022),
        ids: ExternalIds::default(),
        season: Some(2),
        number: Some(5),
        air_date: None,
        absolute: None,
    }
}

#[tokio::test]
async fn the_public_example_polls_a_feed_and_searches_with_stable_ids() {
    let run = Run::new(&[]).await;
    let public = run.indexer("public");
    assert!(public.has_feed());

    let first = public.feed_page(None).await.unwrap();
    let names: Vec<&str> = first.releases.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "Mecanajje.S02E05.1080p.WEB-DL-GRP",
            "The.Vuxmor.1999.2160p.UHD.BluRay-GRP"
        ]
    );
    let top = &first.releases[0];
    assert_eq!(
        top.id,
        ReleaseId::with_site_id(&IndexerId::new("public"), &top.name, Some("1003")),
        "rule C: the site id joins"
    );
    assert_eq!(top.bytes, Some(1_503_238_554));
    assert_eq!((top.seeders, top.peers), (Some(12), Some(15)));
    assert_eq!(top.published_at.as_deref(), Some("2024-12-06T18:43:40Z"));

    let next = first.next.clone().expect("more pages");
    let second = public.feed_page(Some(&next)).await.unwrap();
    assert_eq!(second.releases[0].name, "Arrival.2016.1080p.BluRay-GRP");
    assert!(second.next.is_none(), "the last page");

    let again = public.feed_page(None).await.unwrap();
    assert_eq!(again.releases, first.releases, "the same ids every time");

    let found = public.search(&mecanajje()).await.unwrap();
    assert_eq!(found[0].name, "Mecanajje.S02E05.1080p.WEB-DL-GRP");
    assert_eq!(
        run.asked().last().map(String::as_str),
        Some(
            r#"torrents {"episode": "5", "limit": "50", "page": "2", "query": "Mecanajje", "season": "2", "type": "tv"}"#
        ),
        "the adapter's next page and its query"
    );
}

/// `pages_per_search` is 2: an Adapter that always has a next page is asked for two, and a Feed
/// page is one request whatever the Adapter says.
#[tokio::test]
async fn an_adapter_that_asks_for_more_is_not_given_more() {
    let run = Run::new(&[]).await;
    let public = run.indexer("public");
    public.search(&mecanajje()).await.unwrap();
    assert_eq!(run.asked().len(), 2, "{:?}", run.asked());
    public.feed_page(None).await.unwrap();
    assert_eq!(run.asked().len(), 3);
}

/// What a site finds by is asked of it once, before the first search, and wins over what the
/// Tracker has saved.
#[tokio::test]
async fn a_torznab_site_is_searched_by_what_it_says_it_finds_by() {
    let yaml = include_str!("../adapters/torznab/adapter.yaml");
    let run = Run::new(&[("keyed", yaml)]).await;
    let mut tracker = run.indexers.get(&IndexerId::new("keyed")).unwrap();
    (tracker.variables).insert("film_by".to_owned(), "Name".to_owned());
    let film = SearchQuery {
        kind: Kind::Film,
        ids: ExternalIds {
            imdb_id: Some("tt0000003".to_owned()),
            ..ExternalIds::default()
        },
        season: None,
        number: None,
        ..mecanajje()
    };
    let show = SearchQuery {
        ids: ExternalIds {
            tvdb_id: Some(900_010),
            ..ExternalIds::default()
        },
        ..mecanajje()
    };
    // As an anime's season is asked for.
    let anime = SearchQuery {
        season: None,
        number: None,
        ..show.clone()
    };
    let mut terms = Vec::new();
    for query in [film, show, anime] {
        // Built anew, as each save does.
        let indexer = (run.indexers).adapter_indexer(&IndexerId::new("keyed"), &tracker);
        let indexer = indexer.unwrap();
        indexer.search(&query).await.unwrap();
        terms.extend(indexer.search_terms(&query).await);
    }
    assert_eq!(terms[0], "imdbid=tt0000003");
    assert!(terms[1].starts_with("tvdbid=900010 "), "{terms:?}");
    assert_eq!(terms[2], "tvdbid=900010");
    let asked = run.asked.lock().unwrap().clone();
    let by: Vec<[Option<&str>; 3]> = (asked.iter())
        .map(|(_, query, _)| {
            ["t", "imdbid", "tvdbid"].map(|key| query.get(key).map(String::as_str))
        })
        .collect();
    assert_eq!(
        by,
        [
            [Some("caps"), None, None],
            [Some("movie"), Some("tt0000003"), None],
            [Some("tvsearch"), None, Some("900010")],
            [Some("tvsearch"), None, Some("900010")],
        ]
    );
}

/// A site that does not say is searched as the Tracker has it, else by the default. It is asked
/// again only after an answer that says nothing of what it finds by, such as an error.
#[tokio::test]
async fn a_site_that_does_not_say_what_it_finds_by_is_still_searched() {
    for (code, asked_again) in [(404, false), (500, true), (401, true)] {
        let yaml = format!(
            r#"
variables:
  - {{name: api_key, label: Key, secret: true}}
  - {{name: by, label: By, found: true, default: name}}
search: [show]
source: |
  fn feed_request(feed) {{ #{{ url: url(feed.url, "torrents") }} }}
  fn capabilities_request(feed) {{ #{{ url: url(feed.url, "status/{code}") }} }}
  fn search_request(query) {{ #{{ url: url(query.url, "torrents", #{{ by: query.variables.by }}) }} }}
  fn parse(response) {{
      if response.status != 200 {{ throw site_said("HTTP " + response.status); }}
      #{{ listings: [] }}
  }}
"#
        );
        let run = Run::new(&[("keyed", &yaml)]).await;
        for _ in 0..2 {
            run.indexer("keyed").search(&mecanajje()).await.unwrap();
        }
        let searches = run.asked();
        assert_eq!(searches, [r#"torrents {"by": "name"}"#; 2], "{code}");
        let caps = run.arrived.load(Ordering::SeqCst) - searches.len();
        assert_eq!(caps, if asked_again { 2 } else { 1 }, "{code}");
    }
}

/// Lists shows only, and searches by name and `episode_tag`.
const SHOWS: &str = r#"
search: [show]
source: |
  fn feed_request(feed) { #{ url: url(feed.url, "api/latest") } }
  fn search_request(query) {
      #{ url: url(query.url, "torrents", #{ query: query.name + " " + episode_tag(query) }) }
  }
  fn parse(response) { #{ listings: [] } }
"#;

/// A show tagged `anime` is asked for as a `show`, so an Adapter listing only `show`
/// searches it by its Absolute number; a film it does not list is never sent.
#[tokio::test]
async fn an_adapter_listing_show_is_asked_for_an_anime_part() {
    let run = Run::new(&[("other", SHOWS)]).await;
    let other = run.indexer("other");
    let frieren = SearchQuery {
        name: "Frieren".to_owned(),
        year: Some(2023),
        season: Some(1),
        number: Some(13),
        absolute: Some(13),
        ..mecanajje()
    };
    other.search(&frieren).await.unwrap();
    assert_eq!(run.asked(), [r#"torrents {"query": "Frieren 13"}"#]);

    let film = SearchQuery {
        kind: Kind::Film,
        ..frieren
    };
    other.search(&film).await.unwrap();
    assert_eq!(run.asked().len(), 1, "a film is not in its search list");
}

/// A site paged by number, three to a page. Two Releases arrived between the requests, so
/// page 2 starts with page 1's last two.
const PAGED: &str = r#"
source: |
  fn feed_request(feed) {
      let page = if feed.next == () { 1 } else { feed.next };
      #{ url: url(feed.url, "api/latest"), state: page }
  }
  fn parse(response) {
      if response.state == 1 {
          #{ listings: [at("A", 3), at("B", 2), at("C", 1)], next: 2 }
      } else {
          #{ listings: [at("B", 2), at("C", 1), at("D", 0)] }
      }
  }
  fn at(name, second) {
      #{ name: name + ".2024.1080p", link: "magnet:?xt=urn:btih:" + name,
         published_at: "2024-12-06T18:43:0" + second + "Z" }
  }
"#;

/// One page with its second Listing newer than its first.
const UNSORTED: &str = r#"
source: |
  fn feed_request(feed) { #{ url: url(feed.url, "api/latest") } }
  fn parse(response) {
      #{ listings: [
          #{ name: "Older.2024.1080p", link: "magnet:?xt=urn:btih:1", published_at: "2024-12-06T18:43:40Z" },
          #{ name: "Newer.2024.1080p", link: "magnet:?xt=urn:btih:2", published_at: "2024-12-06T18:43:41Z" },
      ] }
  }
"#;

#[tokio::test]
async fn a_feed_page_repeating_the_page_before_is_newest_first() {
    let run = Run::new(&[("other", PAGED)]).await;
    let other = run.indexer("other");
    let first = other.feed_page(None).await.unwrap();
    let next = first.next.expect("a second page");
    let second = other.feed_page(Some(&next)).await.unwrap();
    let names: Vec<&str> = second.releases.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["B.2024.1080p", "C.2024.1080p", "D.2024.1080p"]);
}

#[tokio::test]
async fn a_feed_page_out_of_order_in_itself_fails() {
    let run = Run::new(&[("other", UNSORTED)]).await;
    let error = run.indexer("other").feed_page(None).await.unwrap_err();
    assert!(
        error
            .message
            .contains("Feed not newest first: Newer.2024.1080p is newer than the listing above it"),
        "{error:?}"
    );
}

/// A date ahead of now is wrong, so it says nothing of the order.
#[tokio::test]
async fn a_feed_page_with_a_date_ahead_of_now_is_still_read() {
    let ahead = UNSORTED.replace("2024-12-06T18:43:41Z", "9999-01-01T00:00:00Z");
    let run = Run::new(&[("other", &ahead)]).await;
    let page = run.indexer("other").feed_page(None).await.unwrap();
    assert_eq!(page.releases.len(), 2);
    assert!(page.ahead.contains(&page.releases[1].id));
    assert_eq!(page.ahead.len(), 1);
}

const OTHER_HOST: &str = r#"
hosts: [api.tracker.example]
source: |
  fn feed_request(feed) { #{ url: "http://elsewhere.example/api" } }
  fn parse(response) { #{ listings: [] } }
"#;

#[tokio::test]
async fn a_request_to_a_host_outside_hosts_is_refused() {
    let run = Run::new(&[("other", OTHER_HOST)]).await;
    let error = run.indexer("other").feed_page(None).await.unwrap_err();
    assert!(
        error
            .message
            .contains("elsewhere.example, which is not one of its hosts"),
        "{error:?}"
    );
    assert!(run.asked().is_empty());
}

/// The Adapter names the key by marker; the site gets the key and echoes it in a header,
/// the body and a link. What the Adapter received comes back as its `next`, whole.
const KEYED: &str = r#"
variables: [{name: api_key, label: API Key, secret: true}]
source: |
  fn feed_request(feed) {
      #{ url: url(feed.url, "keyed", #{ apikey: access("api_key") }),
         headers: #{ "x-api-key": access("api_key") },
         state: feed }
  }
  fn parse(response) {
      if response.status == 401 { throw signed_out(response.body); }
      let link = response.json().link;
      link.replace("HOST", "127.0.0.1");
      #{ listings: [#{ name: "Film.2024.1080p.WEB-DL-GRP", link: link,
                       published_at: "2024-12-06T18:43:40Z" }],
         next: response }
  }
"#;

#[tokio::test]
async fn an_adapter_never_sees_a_secret_value() {
    let run = Run::new(&[("keyed", KEYED)]).await;
    let page = run.indexer("keyed").feed_page(None).await.unwrap();
    let asked = run.asked.lock().unwrap().clone();
    assert_eq!(asked[0].2.as_deref(), Some(KEY), "the site got the key");

    let received = serde_json::to_string(&page.next).unwrap();
    let link = page.releases[0].link.as_str().to_owned();
    for (place, text) in [
        ("what the adapter received", &received),
        ("the link", &link),
    ] {
        assert!(!text.contains(KEY), "{place}: {text}");
        assert!(!text.contains(&urlencode(KEY)), "{place}: {text}");
    }
    assert!(received.contains("⟦access:api_key⟧"), "{received}");
    assert!(link.contains("passkey=⟦access:api_key:pct⟧"), "{link}");
    let access = Access::default().with("api_key", KEY);
    assert!(
        access.fill(&page.releases[0].link).is_ok(),
        "fillable on fetch"
    );
}

/// The password holds a space, which a query spells `+`.
#[tokio::test]
async fn an_adapter_reads_its_url_as_it_wrote_it_and_no_marker_or_cookie_of_the_site() {
    let echoed = r#"
source: |
  fn feed_request(feed) {
      #{ url: url(feed.url, "echo", #{ a: access("password") }), query: #{ b: access("password") } }
  }
  fn parse(response) { #{ listings: [], next: response } }
"#;
    let run = Run::new(&[("other", echoed)]).await;
    let page = run.indexer("challenged").feed_page(None).await.unwrap();
    let received = page.next.unwrap().0;
    assert_eq!(
        received["url"],
        format!(
            "{}echo?a=⟦access:password:pct⟧&b=⟦access:password:pct⟧",
            run.url
        )
    );
    assert_eq!(received["headers"]["set-cookie"], "<set-cookie>");
    let body = received["body"].as_str().unwrap();
    assert!(body.contains("access:username"), "{body}");
    assert_eq!(SecretMarker::names_in(body).count(), 0, "{body}");
}

/// In what a poll answers, and in what a Sign-in hold keeps.
#[tokio::test]
async fn an_adapters_error_text_is_cut() {
    let said = r#"
source: |
  fn feed_request(feed) { #{ url: url(feed.url, "echo") } }
  fn parse(response) { throw changed(response.body); }
"#;
    let refused = r#"
sign_in: [form]
source: |
  fn login(sign_in) {
      if sign_in.response == () { return #{ url: url(sign_in.url, "echo") }; }
      throw challenge(sign_in.response.body);
  }
  fn feed_request(feed) { #{ url: url(feed.url, "echo") } }
  fn parse(response) { #{ listings: [] } }
"#;
    let run = Run::new(&[("other", said), ("token", refused)]).await;
    let error = run.indexer("other").feed_page(None).await.unwrap_err();
    assert_eq!(error.message.chars().count(), 300, "{error:?}");
    run.indexer("tokened").feed_page(None).await.unwrap_err();
    let listed = run.call("tracker_list", json!({})).await.unwrap();
    let hold = (listed["trackers"].as_array().unwrap().iter())
        .find(|tracker| tracker["id"] == "tokened")
        .map(|tracker| tracker["sign_in_hold"].clone())
        .unwrap();
    let kept = hold["message"].as_str().unwrap();
    assert_eq!(kept.chars().count(), 300, "{hold}");
}

#[tokio::test]
async fn a_header_the_connection_sets_is_refused() {
    for name in ["Host", "content-length", "Transfer-Encoding", "connection"] {
        let adapter = format!(
            r##"
source: |
  fn feed_request(feed) {{ #{{ url: url(feed.url, "signed"), headers: #{{ "{name}": "1" }} }} }}
  fn parse(response) {{ #{{ listings: [] }} }}
"##
        );
        let run = Run::new(&[("other", &adapter)]).await;
        let error = run.indexer("other").feed_page(None).await.unwrap_err();
        assert_eq!(error.kind, ErrorKind::InvalidInput, "{name}: {error:?}");
        assert_eq!(run.arrived.load(Ordering::SeqCst), 0, "{name}");
    }
}

/// A form sign-in whose site always answers with a CAPTCHA.
const CHALLENGED: &str = r#"
sign_in: [form]
source: |
  fn login(sign_in) {
      if sign_in.response == () { return #{ url: url(sign_in.url, "signed") }; }
      throw challenge("a CAPTCHA");
  }
  fn feed_request(feed) { #{ url: url(feed.url, "signed") } }
  fn parse(response) { #{ listings: [] } }
"#;

#[tokio::test]
async fn a_form_sign_in_answered_with_a_challenge_is_held() {
    let run = Run::new(&[("other", CHALLENGED)]).await;
    for _ in 0..2 {
        let refused = run.indexer("challenged").feed_page(None).await.unwrap_err();
        assert_eq!(refused.kind, ErrorKind::Forbidden, "{refused:?}");
        assert_eq!(refused.message, "signed out: the site asks for a CAPTCHA");
    }
    assert_eq!(run.asked().len(), 1, "one sign-in, then held");
}

/// "Signed in" is the named `session_cookie` coming back; the site sets `sid`.
#[tokio::test]
async fn a_sign_in_counts_only_once_its_session_cookie_came_back() {
    for (cookie, signs_in) in [("sid", true), ("pass", false)] {
        let adapter = TOKENED.replace(
            "sign_in: [form]",
            &format!("sign_in: [form]\nsession_cookie: {cookie}"),
        );
        let run = Run::new(&[("token", &adapter)]).await;
        for _ in 0..2 {
            let page = run.indexer("tokened").feed_page(None).await;
            match page {
                Ok(_) => assert!(signs_in, "{cookie}"),
                Err(error) => {
                    assert!(!signs_in, "{cookie}: {error:?}");
                    assert_eq!(error.kind, ErrorKind::Forbidden);
                    assert_eq!(error.message, "signed out: the site set no pass cookie");
                }
            }
        }
        let posts = (run.asked().iter())
            .filter(|asked| asked.starts_with("token"))
            .count();
        assert_eq!(posts, 1, "{cookie}: one sign-in, kept or held");
    }
}

/// A site answering every request with a 429.
const BUSY: &str = r#"
source: |
  fn feed_request(feed) { #{ url: url(feed.url, "busy") } }
  fn parse(response) { #{ listings: [] } }
"#;

/// `tracker_list` says what Bowerbird holds of each Indexer without calling the site: a
/// session from a form sign-in, a refused sign-in, and a pause the site asked for.
#[tokio::test]
async fn tracker_list_says_signed_in_refused_and_paused() {
    let run = Run::new(&[("other", CHALLENGED), ("token", TOKENED), ("keyed", BUSY)]).await;
    let mut registry = bowerbird_core::Registry::default();
    bowerbird_indexers::register(
        &mut registry,
        &run.indexers,
        &bowerbird_core::EventBus::default(),
        10,
        Arc::new(|_| Box::pin(async {})),
        bowerbird_settings::config::no_source(),
    )
    .unwrap();
    let list = async || {
        let context = bowerbird_core::CallContext {
            caller: bowerbird_core::Caller::User(bowerbird_core::id::UserId::generate()),
        };
        let answer = registry
            .call(context, "tracker_list", json!({}))
            .await
            .unwrap();
        let indexers = answer["trackers"].as_array().unwrap().clone();
        (indexers.into_iter())
            .map(|indexer| (indexer["id"].as_str().unwrap().to_owned(), indexer))
            .collect::<BTreeMap<String, Value>>()
    };
    let before = list().await;
    for id in ["public", "challenged", "tokened", "keyed"] {
        assert_eq!(before[id]["standing"], "none", "{id}: {before:?}");
        assert!(before[id].get("sign_in_hold").is_none(), "{id}: {before:?}");
        assert!(
            before[id].get("refused_until").is_none(),
            "{id}: {before:?}"
        );
    }

    for id in ["challenged", "tokened", "keyed"] {
        let _ = run.indexer(id).feed_page(None).await;
    }
    let after = list().await;
    assert_eq!(after["tokened"]["standing"], "signed_in", "{after:?}");
    assert_eq!(after["challenged"]["standing"], "sign_in_held", "{after:?}");
    assert_eq!(
        after["keyed"]["standing"], "none",
        "a 429 says nothing of the key"
    );
    assert!(
        (after["challenged"]["sign_in_hold"]["message"]
            .as_str()
            .unwrap())
        .contains("a CAPTCHA"),
        "{after:?}"
    );
    let paused = after["keyed"]["refused_until"].as_str().unwrap();
    let wait = (paused.parse::<jiff::Timestamp>().unwrap())
        .duration_since(jiff::Timestamp::now())
        .as_secs();
    assert!(
        (590..=601).contains(&wait),
        "ten minutes, where the site asked for two: {paused}"
    );
    assert!(after["public"].get("refused_until").is_none(), "{after:?}");
}

/// A Tracker with no form sign-in reads as the site last answered its key.
#[tokio::test]
async fn tracker_list_says_a_key_works_or_is_refused() {
    let run = Run::new(&[("keyed", KEYED), ("other", SIGNED_OUT)]).await;
    run.indexer("keyed").feed_page(None).await.unwrap();
    let refused = run.indexer("other").feed_page(None).await.unwrap_err();
    assert_eq!(refused.kind, ErrorKind::Forbidden, "{refused:?}");

    let answer = run.call("tracker_list", json!({})).await.unwrap();
    let standing: BTreeMap<&str, &str> = (answer["trackers"].as_array().unwrap().iter())
        .map(|listed| {
            let id = listed["id"].as_str().unwrap();
            (id, listed["standing"].as_str().unwrap())
        })
        .collect();
    assert_eq!(standing["keyed"], "working", "{answer}");
    assert_eq!(standing["other"], "refused", "{answer}");
    assert_eq!(standing["public"], "none", "not called: {answer}");
}

/// A Feed page with status `code`, read by a `parse` that throws nothing, or that throws
/// `site_said` on any status but 200 as the shipped Adapters do.
fn answering(code: u16, site_said: bool) -> String {
    let check = if site_said {
        r#"if response.status != 200 { throw site_said("HTTP " + response.status); }"#
    } else {
        ""
    };
    format!(
        r#"
source: |
  fn feed_request(feed) {{ #{{ url: url(feed.url, "status/{code}") }} }}
  fn parse(response) {{ {check} #{{ listings: [] }} }}
"#
    )
}

/// A 4xx page is the site answering. 401 and 403 refuse the key; any other but 408
/// and 429 means the Adapter is out of step. A 408 or a 5xx went unanswered.
#[tokio::test]
async fn a_4xx_page_is_an_answer() {
    use ErrorKind::{Forbidden, Unavailable};
    let changed = Some(FailingCause::Changed);
    for site_said in [false, true] {
        for (code, kind, cause, standing) in [
            (400, Unavailable, changed, "none"),
            (404, Unavailable, changed, "none"),
            (410, Unavailable, changed, "none"),
            (401, Forbidden, None, "refused"),
            (403, Forbidden, None, "refused"),
            (408, Unavailable, None, "none"),
            (500, Unavailable, None, "none"),
            (503, Unavailable, None, "none"),
        ] {
            let adapter = answering(code, site_said);
            let run = Run::new(&[("other", &adapter)]).await;
            let error = run.indexer("other").feed_page(None).await.unwrap_err();
            let case = format!("{code}, site_said {site_said}: {error:?}");
            assert_eq!((error.kind, error.indexer_failing), (kind, cause), "{case}");
            assert!(error.retry_after.is_none(), "{case}");
            let said = match kind {
                Forbidden => UNAUTHORIZED.to_owned(),
                _ => format!("HTTP {code}"),
            };
            assert!(error.message.contains(&said), "{case}");
            let answer = run.call("tracker_list", json!({})).await.unwrap();
            let other = (answer["trackers"].as_array().unwrap().iter())
                .find(|listed| listed["id"] == "other")
                .unwrap();
            assert_eq!(other["standing"], standing, "{case}");
        }
    }
}

/// A 503 that names no wait, and a 429 that names none to speak of, pause the Tracker ten minutes: its searches are held,
/// and the next call asks the site nothing.
#[tokio::test]
async fn a_503_pauses_the_tracker() {
    let down = answering(503, true);
    let no_wait = down.replace("status/503", "no_wait");
    let run = Run::new(&[("keyed", &no_wait), ("other", &down)]).await;
    let other = run.indexer("other");
    assert_eq!(other.search_wait().await, None);
    let error = other.feed_page(None).await.unwrap_err();
    assert!(error.message.contains("HTTP 503"), "{error:?}");
    let _ = run.indexer("keyed").feed_page(None).await;
    assert!(run.indexer("keyed").search_wait().await.is_some());
    let wait = other.search_wait().await.unwrap();
    assert_eq!(wait.why, NotSearched::RateLimited);
    let left = wait.until - bowerbird_core::date::now_seconds();
    assert!((590..=601).contains(&left), "{left}");
    let refused = other.feed_page(None).await.unwrap_err();
    assert!(refused.retry_after.is_some(), "{refused:?}");
}

/// A 403 the Adapter calls the site's call limit pauses the Tracker as a 429 does. It says
/// nothing of the key.
#[tokio::test]
async fn a_call_limit_on_a_403_pauses_the_tracker_and_refuses_no_key() {
    let adapter = answering(403, true).replace("site_said(", "call_limit(");
    let run = Run::new(&[("other", &adapter)]).await;
    let other = run.indexer("other");
    let error = other.feed_page(None).await.unwrap_err();
    assert_eq!(
        (error.kind, error.indexer_failing),
        (ErrorKind::Unavailable, None),
        "{error:?}"
    );
    assert!(error.retry_after.is_some(), "{error:?}");
    let wait = other.search_wait().await.unwrap();
    assert_eq!(wait.why, NotSearched::RateLimited);
    let answer = run.call("tracker_list", json!({})).await.unwrap();
    let listed = answer["trackers"].as_array().unwrap().iter();
    let other = listed.clone().find(|listed| listed["id"] == "other");
    assert_eq!(other.unwrap()["standing"], "none", "{answer}");
}

/// A sign-in step's error page reads as a Feed page's does. A 401 or 403 is a
/// refused sign-in, held. Any other 4xx but 408 means the Adapter is out of step. A 408 or
/// a 5xx went unanswered. Once the password was sent, every failure is held.
#[tokio::test]
async fn a_sign_in_steps_4xx_page_is_an_answer() {
    use ErrorKind::{Forbidden, Unavailable};
    let (changed, refused) = (Some(FailingCause::Changed), Some(FailingCause::Refused));
    let password = r#"#{ pass: access("password") }"#;
    for (code, form, kind, cause, held) in [
        (401, "#{}", Forbidden, None, true),
        (403, "#{}", Forbidden, None, true),
        (403, password, Forbidden, None, true),
        (400, "#{}", Unavailable, changed, false),
        (404, "#{}", Unavailable, changed, false),
        (410, "#{}", Unavailable, changed, false),
        (404, password, Unavailable, changed, true),
        (408, "#{}", Unavailable, None, false),
        (500, "#{}", Unavailable, None, false),
        (503, "#{}", Unavailable, None, false),
        (503, password, Unavailable, refused, true),
    ] {
        // As the shipped Adapters do, and as an Adapter reading JSON off an HTML page does.
        for check in [
            r#"if sign_in.response.status != 200 { throw site_said("HTTP " + sign_in.response.status); }"#,
            "sign_in.response.json()",
        ] {
            let adapter = format!(
                r#"
sign_in: [form]
source: |
  fn login(sign_in) {{
      if sign_in.response == () {{ return #{{ method: "POST", url: url(sign_in.url, "status/{code}"), form: {form} }}; }}
      {check}
  }}
  fn feed_request(feed) {{ #{{ url: url(feed.url, "signed") }} }}
  fn parse(response) {{ #{{ listings: [] }} }}
"#
            );
            let run = Run::new(&[("other", &adapter)]).await;
            let error = run.indexer("challenged").feed_page(None).await.unwrap_err();
            let case = format!("{code}, {form}, {check}: {error:?}");
            assert_eq!((error.kind, error.indexer_failing), (kind, cause), "{case}");
            let said = match kind {
                Forbidden => UNAUTHORIZED.to_owned(),
                _ => format!("HTTP {code}"),
            };
            assert!(error.message.contains(&said), "{case}");
            let _ = run.indexer("challenged").feed_page(None).await;
            let tries = run.arrived.load(Ordering::SeqCst);
            // A 503 pauses the Tracker, so its next call does not reach the site.
            let once = held || code == 503;
            assert_eq!(tries, if once { 1 } else { 2 }, "{case}");
        }
    }
}

/// An untyped `login` error with no error page to read is the Adapter's own bug.
#[tokio::test]
async fn an_untyped_login_error_before_any_page_is_changed() {
    let adapter = r#"
sign_in: [form]
source: |
  fn login(sign_in) { throw "boom"; }
  fn feed_request(feed) { #{ url: url(feed.url, "signed") } }
  fn parse(response) { #{ listings: [] } }
"#;
    let run = Run::new(&[("other", adapter)]).await;
    let error = run.indexer("challenged").feed_page(None).await.unwrap_err();
    assert_eq!(
        (error.kind, error.indexer_failing),
        (ErrorKind::Unavailable, Some(FailingCause::Changed)),
        "{error:?}"
    );
}

fn standing(answer: &Value, id: &str) -> String {
    (answer["trackers"].as_array().unwrap().iter())
        .find(|listed| listed["id"] == id)
        .map(|listed| listed["standing"].as_str().unwrap().to_owned())
        .unwrap()
}

/// A Cloudflare challenge is a 403 that refuses a robot, not the key. It reads as
/// `challenge`: a key Tracker is not Refused, and a form session is not signed in again.
/// An Adapter's own typed failure still wins.
#[tokio::test]
async fn a_challenge_page_reads_as_challenge_not_a_refused_key() {
    for site_said in [false, true] {
        let adapter = answering(403, site_said).replace("status/403", "challenge");
        let feed = TOKENED.replace(
            r#"url(feed.url, "signed")"#,
            r#"url(feed.url, "challenge")"#,
        );
        let run = Run::new(&[("other", &adapter), ("token", &feed)]).await;
        for id in ["other", "tokened", "tokened"] {
            let error = run.indexer(id).feed_page(None).await.unwrap_err();
            let case = format!("{id}, site_said {site_said}: {error:?}");
            assert_eq!(error.kind, ErrorKind::Forbidden, "{case}");
            assert_eq!(
                error.message, "signed out: the site asks for a browser check",
                "{case}"
            );
        }
        let posts = (run.asked().iter())
            .filter(|asked| asked.starts_with("token"))
            .count();
        assert_eq!(posts, 1, "site_said {site_said}: the session stays");
        let answer = run.call("tracker_list", json!({})).await.unwrap();
        assert_eq!(standing(&answer, "other"), "none", "{answer}");
        assert_eq!(standing(&answer, "tokened"), "signed_in", "{answer}");
    }
    let typed = (answering(403, false).replace("status/403", "challenge"))
        .replace("#{ listings: [] }", r#"throw signed_out("banned");"#);
    let run = Run::new(&[("other", &typed)]).await;
    let error = run.indexer("other").feed_page(None).await.unwrap_err();
    assert_eq!(error.message, UNAUTHORIZED, "{error:?}");
}

/// A sign-in answered with a challenge stops there, as a challenge. Held only once
/// the password went out; otherwise the next call tries again.
#[tokio::test]
async fn a_sign_in_answered_with_a_challenge_page_stops_as_a_challenge() {
    let login = |form: &str| {
        format!(
            r#"
sign_in: [form]
source: |
  fn login(sign_in) {{
      if sign_in.response == () {{ return #{{ method: "POST", url: url(sign_in.url, "challenge"), form: {form} }}; }}
      throw changed("login read the page");
  }}
  fn feed_request(feed) {{ #{{ url: url(feed.url, "signed") }} }}
  fn parse(response) {{ #{{ listings: [] }} }}
"#
        )
    };
    for (form, held) in [("#{}", false), (r#"#{ pass: access("password") }"#, true)] {
        let run = Run::new(&[("token", &login(form))]).await;
        for _ in 0..2 {
            let error = run.indexer("tokened").feed_page(None).await.unwrap_err();
            assert_eq!(error.kind, ErrorKind::Forbidden, "{form}: {error:?}");
            assert!(
                error.message.contains("a browser check"),
                "{form}: {error:?}"
            );
        }
        let answer = run.call("tracker_list", json!({})).await.unwrap();
        let standing = standing(&answer, "tokened");
        assert_eq!(standing == "sign_in_held", held, "{form}: {answer}");
        let tries = if held { 1 } else { 2 };
        assert_eq!(run.arrived.load(Ordering::Relaxed), tries, "{form}");
    }
}

/// A page for the member `ada`, whose name is also a word of a Release.
const MEMBERS: &str = "ada, correct horse<b>Made.Up.ada.Film.2024.1080p.WEB-DL-GRP</b>";

const NAMED: &str = r#"
sign_in: [form]
search: [film, show]
source: |
  fn login(sign_in) {
      if sign_in.response != () { return (); }
      #{ method: "POST", url: url(sign_in.url, "token"), form: #{ user: access("username"), pass: access("password") } }
  }
  fn feed_request(feed) { #{ url: url(feed.url, "members") } }
  fn search_request(query) { #{ url: url(query.url, "members", #{ after: query.next }) } }
  fn parse(response) {
      let name = response.html().text("b");
      let row = |name| #{ name: name, link: response.url.split("members")[0] + "file", published_at: response.received_at };
      #{ listings: [row.call(name), row.call(response.body)], next: name }
  }
"#;

/// The user name is a common word: a Release keeps its name, while the password stays a marker
/// everywhere and so does the user name in what is held of the site's answers.
#[tokio::test]
async fn a_user_name_inside_a_release_name_leaves_the_name_whole() {
    let run = Run::new(&[("token", NAMED)]).await;
    let input = json!({ "indexer_id": "tokened", "query": mecanajje() });
    let answer = run.call("indexer_test", input).await.unwrap();
    let whole = "Made.Up.ada.Film.2024.1080p.WEB-DL-GRP";
    assert_eq!(answer["releases"][0]["name"], whole, "{answer}");
    assert_eq!(answer["listings"][0]["name"], whole, "{answer}");
    assert_eq!(
        answer["releases"][1]["name"],
        format!("ada, ⟦access:password⟧<b>{whole}</b>"),
        "{answer}"
    );

    let held = run
        .call("indexer_response", json!({ "indexer_id": "tokened" }))
        .await
        .unwrap();
    let marked = whole.replace("ada", "⟦access:username⟧");
    let second = &held["responses"][0];
    assert_eq!(
        second["response"]["body"],
        format!("⟦access:username⟧, ⟦access:password⟧<b>{marked}</b>"),
        "{held}"
    );
    let asked = second["request"]["url"].as_str().unwrap();
    assert!(
        asked.ends_with(&format!("members?after={marked}")),
        "{held}"
    );
}

/// Posts back the form's hidden token, which the Adapter sees only as a marker.
const TOKENED: &str = r#"
sign_in: [form]
source: |
  fn login(sign_in) {
      let response = sign_in.response;
      if response == () { return #{ url: url(sign_in.url, "token"), state: "form" }; }
      if response.state == "form" {
          let fk = response.html().first("input[name=fk]").attr("value");
          if fk != "⟦access:session.fk⟧" { throw changed("not marked: " + fk); }
          return #{ method: "POST", url: url(sign_in.url, "token"), form: #{ fk: fk }, state: "sent" };
      }
      ()
  }
  fn feed_request(feed) { #{ url: url(feed.url, "signed") } }
  fn parse(response) { #{ listings: [] } }
"#;

#[tokio::test]
async fn a_form_token_the_site_set_as_a_cookie_is_posted_back() {
    let run = Run::new(&[("token", TOKENED)]).await;
    run.indexer("tokened").feed_page(None).await.unwrap();
    let asked = run.asked.lock().unwrap().clone();
    let posted = &asked[0];
    assert_eq!(posted.0, "token");
    assert_eq!(posted.1["fk"], TOKEN, "filled on the wire");
    assert_eq!(posted.2.as_deref(), Some(format!("fk={TOKEN}").as_str()));
    assert_eq!(
        asked[1].2.as_deref(),
        Some(format!("fk={TOKEN}; sid=signed-in-session").as_str()),
        "the session after it"
    );
}

/// A sign-in whose `json` throws on a 503 page: the site is down, not the Adapter
/// failing; once the password was sent, the sign-in is held as `refused`.
#[tokio::test]
async fn a_sign_in_reading_a_503_page_is_not_changed() {
    let login = |form: &str| {
        format!(
            r#"
sign_in: [form]
source: |
  fn login(sign_in) {{
      if sign_in.response == () {{ return #{{ method: "POST", url: url(sign_in.url, "down"), form: {form} }}; }}
      sign_in.response.json()
  }}
  fn feed_request(feed) {{ #{{ url: url(feed.url, "signed") }} }}
  fn parse(response) {{ #{{ listings: [] }} }}
"#
        )
    };
    for (form, failing) in [
        ("#{}", None),
        (
            r#"#{ pass: access("password") }"#,
            Some(FailingCause::Refused),
        ),
    ] {
        let run = Run::new(&[("token", &login(form))]).await;
        let error = run.indexer("tokened").feed_page(None).await.unwrap_err();
        assert_eq!(error.kind, ErrorKind::Unavailable, "{form}: {error:?}");
        assert_eq!(error.indexer_failing, failing, "{form}: {error:?}");
    }
}

const MISSPELLED: &str = r#"
source: |
  fn feed_request(feed) { #{ url: url(feed.url, "api/latest") } }
  fn parse(response) {
      #{ listings: [#{ name: "Film.2024.1080p", link: "magnet:?xt=urn:btih:1", seeder: 5 }] }
  }
"#;

const SIGNED_OUT: &str = r#"
source: |
  fn feed_request(feed) { #{ url: url(feed.url, "api/latest") } }
  fn parse(response) { throw signed_out("the cookie expired"); }
"#;

const GARBAGE: &str = r#"
source: |
  fn feed_request(feed) { #{ url: url(feed.url, "api/latest") } }
  fn parse(response) {
      #{ listings: [
          #{ name: "Kept.2024.1080p", link: "magnet:?xt=urn:btih:1", published_at: "2024-12-06T18:43:40Z" },
          #{ name: "No.Date.2024.1080p", link: "magnet:?xt=urn:btih:2" },
          #{ link: "magnet:?xt=urn:btih:3", published_at: "2024-12-06T18:43:40Z" },
      ] }
  }
"#;

#[tokio::test]
async fn a_page_failing_the_contract_fails_closed_with_its_reason() {
    // `signed_out` has no cause: the engine reads Forbidden as `refused`.
    let changed = Some(FailingCause::Changed);
    let cases = [
        (
            MISSPELLED,
            ErrorKind::Unavailable,
            changed,
            "unknown field `seeder`",
        ),
        (
            &MISSPELLED.replace("seeder: 5", "download_factor: 0.0"),
            ErrorKind::Unavailable,
            changed,
            "download_factor: 0.0: unknown field `download_factor`",
        ),
        (SIGNED_OUT, ErrorKind::Forbidden, None, UNAUTHORIZED),
        (
            GARBAGE,
            ErrorKind::Unavailable,
            Some(FailingCause::MostlyDropped),
            "more than half its listings dropped (1 no_name, 1 no_published_at)",
        ),
        (
            UNSORTED,
            ErrorKind::Unavailable,
            changed,
            "Feed not newest first",
        ),
    ];
    for (adapter, kind, failing, message) in cases {
        let run = Run::new(&[("other", adapter)]).await;
        let error = run.indexer("other").feed_page(None).await.unwrap_err();
        assert_eq!(error.kind, kind, "{error:?}");
        assert_eq!(error.indexer_failing, failing, "{error:?}");
        assert!(error.message.contains(message), "{error:?}");
    }
}

/// A Listing has no `seed_rule`: only the Tracker states a seeding rule.
#[tokio::test]
async fn a_listing_still_filling_seed_rule_is_refused_naming_it() {
    let adapter = MISSPELLED.replace("seeder: 5", "seed_rule: #{ min_hours: 72.0 }");
    let run = Run::new(&[("other", &adapter)]).await;
    let error = run.indexer("other").feed_page(None).await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::Unavailable, "{error:?}");
    assert_eq!(
        error.indexer_failing,
        Some(FailingCause::Changed),
        "{error:?}"
    );
    assert!(
        error
            .message
            .contains(r#"seed_rule: {"min_hours":72.0}: unknown field `seed_rule`"#),
        "{error:?}"
    );
}

/// `public-json` broken as an Adapter slips: the error names the Adapter, the function, the
/// field and the value, and `indexer_response` keeps the response to repair it from.
#[tokio::test]
async fn a_broken_adapter_names_the_field_and_value() {
    let public: Adapter = serde_saphyr::from_str(PUBLIC_JSON).unwrap();
    let yaml = |source: String| {
        // JSON is YAML.
        serde_json::to_string(&Adapter {
            source,
            ..public.clone()
        })
        .unwrap()
    };
    let misspelled = yaml(
        public
            .source
            .replace("seeders: row.seeds", "seeder: row.seeds"),
    );
    let misdated = yaml(public.source.replace(
        "from_unix(row.uploaded_unix)",
        r#"date("" + row.uploaded_unix, "%d/%m/%Y")"#,
    ));
    let cases = [
        (
            misspelled,
            "Adapter other: parse: listing 0, seeder: 12: unknown field `seeder`",
        ),
        (
            misdated,
            r#"Adapter other: parse: more than half its listings dropped (2 bad_published_at); first: bad_published_at published_at: "1733510620""#,
        ),
    ];
    for (adapter, message) in cases {
        let run = Run::new(&[("other", adapter.as_str())]).await;
        let error = run.indexer("other").feed_page(None).await.unwrap_err();
        assert!(error.message.starts_with(message), "{error:?}");
        let kept = run.indexers.responses().of(&IndexerId::new("other"));
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].function, "feed_request");
        assert!(kept[0].response.body.contains("1733510620"), "{kept:?}");
    }
}

const HOPS: &str = r#"
source: |
  fn feed_request(feed) { #{ url: url(feed.url, "api/latest") } }
  fn parse(response) {
      let base = response.url.split("api/")[0];
      #{ listings: ["inside", "magnet", "home", "away", "two"].map(|to| #{
          name: "Film.2024.1080p-" + to, link: base + "hop/" + to,
          published_at: "2024-12-06T18:43:40Z" }) }
  }
"#;

/// A link's redirect leaves the Indexer's hosts for a public address, never an internal one,
/// nor a magnet naming two torrents.
#[tokio::test]
async fn a_link_redirect_goes_to_no_internal_address() {
    let run = Run::new(&[("other", HOPS)]).await;
    let other = run.indexer("other");
    let page = other.feed_page(None).await.unwrap();
    let inside = other.fetch_link(&page.releases[0]).await.unwrap_err();
    assert_eq!(inside.kind, ErrorKind::InvalidInput, "{inside:?}");
    assert!(inside.message.contains("http://nas.example:"), "{inside:?}");
    let magnet = other.fetch_link(&page.releases[1]).await.unwrap();
    assert!(matches!(magnet, FetchedLink::Magnet(_)));
    let two = other.fetch_link(&page.releases[4]).await.unwrap_err();
    assert_eq!(two.kind, ErrorKind::InvalidInput, "two torrents: {two:?}");
    for release in &page.releases[2..4] {
        let fetched = other.fetch_link(release).await.unwrap();
        assert!(matches!(fetched, FetchedLink::Torrent(_)), "{release:?}");
    }
    let asked = run.asked();
    let files = asked.iter().filter(|asked| asked.starts_with("file"));
    assert_eq!(files.count(), 2, "home and away: {asked:?}");
}

/// A site with its key in a header, and links with and without one.
const KEY_IN_HEADER: &str = r#"
source: |
  fn feed_request(feed) {
      #{ url: url(feed.url, "api/latest"),
         headers: #{ "X-Api-Key": access("api_key"), Accept: "application/json" } }
  }
  fn parse(response) {
      let base = response.url.split("api/")[0];
      #{ listings: ["file", "hop/home", "hop/away", "file?key=" + access("api_key")].map(|to| #{
          name: "Film.2024.1080p-GRP", link: base + to,
          published_at: "2024-12-06T18:43:40Z" }) }
  }
"#;

/// A bare link gets the Feed request's key header, on the Tracker's own hosts alone, and
/// a link with its own key does not.
#[tokio::test]
async fn a_key_in_a_header_goes_with_a_link_that_holds_none() {
    let run = Run::new(&[("other", KEY_IN_HEADER)]).await;
    let other = run.indexer("other");
    let page = other.feed_page(None).await.unwrap();
    let mut sent = Vec::new();
    for release in &page.releases {
        run.asked.lock().unwrap().clear();
        let fetched = other.fetch_link(release).await.is_ok();
        let asked = run.asked.lock().unwrap();
        let hops: Vec<_> = (asked.iter())
            .map(|(path, _, key)| (path.clone(), key.as_deref() == Some(KEY)))
            .collect();
        sent.push((fetched, hops));
    }
    let hop = |path: &str, keyed| (path.to_owned(), keyed);
    assert_eq!(
        sent,
        [
            (true, vec![hop("file", true)]),
            (true, vec![hop("hop home", true), hop("file", true)]),
            (true, vec![hop("hop away", true), hop("file", false)]),
            (true, vec![hop("file", false)]),
        ]
    );

    let unmarked =
        KEY_IN_HEADER.replace(r#""X-Api-Key": access("api_key")"#, r#""X-Api-Key": "7""#);
    let run = Run::new(&[("other", &unmarked)]).await;
    let other = run.indexer("other");
    let page = other.feed_page(None).await.unwrap();
    other.fetch_link(&page.releases[0]).await.unwrap();
    let last = run.asked.lock().unwrap().pop().unwrap();
    assert_eq!((last.0.as_str(), last.2), ("file", None), "holds no marker");
}

/// A site with a form that also wants a value in a header.
const FORM_AND_HEADER: &str = r#"
sign_in: [form]
source: |
  fn login(sign_in) {
      let response = sign_in.response;
      if response == () { return #{ url: url(sign_in.url, "token"), state: "form" }; }
      if response.state == "form" {
          let fk = response.html().first("input[name=fk]").attr("value");
          return #{ method: "POST", url: url(sign_in.url, "token"), form: #{ fk: fk }, state: "sent" };
      }
      ()
  }
  fn feed_request(feed) {
      #{ url: url(feed.url, "api/latest"), headers: #{ "X-Api-Key": access("password") } }
  }
  fn parse(response) {
      let base = response.url.split("api/")[0];
      #{ listings: ["file", "signed"].map(|to| #{
          name: "Film.2024.1080p-GRP", link: base + to,
          published_at: "2024-12-06T18:43:40Z" }) }
  }
"#;

#[tokio::test]
async fn a_link_on_a_site_with_a_form_gets_the_session_and_the_header() {
    let run = Run::new(&[("token", FORM_AND_HEADER)]).await;
    let tokened = run.indexer("tokened");
    let page = tokened.feed_page(None).await.unwrap();
    run.asked.lock().unwrap().clear();
    for release in &page.releases {
        // `signed` answers no torrent file; what it was sent is what counts.
        let _ = tokened.fetch_link(release).await;
    }
    let asked = run.asked.lock().unwrap();
    let sent: Vec<_> = (asked.iter())
        .map(|(path, _, value)| (path.as_str(), value.is_some()))
        .collect();
    assert_eq!(sent, [("file", true), ("signed", true)]);
    assert_eq!(asked[0].2.as_deref(), Some("correct horse"));
}

/// A form sign-in, a search with a next page, a Feed that is always busy, and a link
/// that redirects once to the torrent file.
const PACED: &str = r#"
sign_in: [form]
search: [show]
source: |
  fn login(sign_in) {
      let response = sign_in.response;
      if response == () { return #{ url: url(sign_in.url, "token"), state: "form" }; }
      if response.state == "form" {
          let fk = response.html().first("input[name=fk]").attr("value");
          return #{ method: "POST", url: url(sign_in.url, "token"), form: #{ fk: fk }, state: "sent" };
      }
      ()
  }
  fn feed_request(feed) { #{ url: url(feed.url, "busy") } }
  fn search_request(query) {
      let page = if query.next == () { 1 } else { query.next };
      #{ url: url(query.url, "torrents", #{ query: query.name, page: page }), state: page }
  }
  fn parse(response) {
      let base = response.url.split("torrents")[0];
      #{ listings: [#{ name: "Mecanajje.S02E05.1080p.WEB-DL-GRP", link: base + "hop/home",
                       published_at: "2024-12-06T18:43:40Z" }],
         next: if response.state == 1 { 2 } }
  }
"#;

/// A sign-in whose first request the site answers with a 429.
const SIGN_IN_BUSY: &str = r#"
sign_in: [form]
source: |
  fn login(sign_in) {
      if sign_in.response == () { return #{ url: url(sign_in.url, "busy") }; }
      ()
  }
  fn feed_request(feed) { #{ url: url(feed.url, "signed") } }
  fn parse(response) { #{ listings: [] } }
"#;

/// Invariant 4 on each path an Adapter Indexer calls out by: the sign-in's two requests,
/// a search and its next page, the `.torrent` link and its redirect. Six requests at one
/// turn per 200 ms with no burst take at least five turns; one sent outside the limit
/// saves a turn. `/metrics` says what each was for.
#[tokio::test]
async fn every_request_to_an_indexer_waits_its_turn() {
    let recorder = PrometheusRecorder::default();
    let _recorder = metrics::set_default_local_recorder(&recorder);
    let run = Run::paced(&[("token", PACED)], json!({"calls": "300/m", "at_once": 1})).await;
    let tokened = run.indexer("tokened");
    let started = Instant::now();
    let found = tokened.search(&mecanajje()).await.unwrap();
    let fetched = tokened.fetch_link(&found[0]).await.unwrap();
    let took = started.elapsed();
    assert!(matches!(fetched, FetchedLink::Torrent(_)));
    assert_eq!(
        run.asked(),
        [
            r#"token {"fk": "f00dfeed0123456789"}"#,
            r#"torrents {"page": "1", "query": "Mecanajje"}"#,
            r#"torrents {"page": "2", "query": "Mecanajje"}"#,
            "hop home {}",
            "file {}",
        ],
        "and the form's GET, unrecorded"
    );
    assert_eq!(run.arrived.load(Ordering::SeqCst), 6);
    assert!(took >= Duration::from_millis(5 * 200), "{took:?}");
    let scrape = recorder.render();
    for purpose in ["sign_in", "search", "torrent_file"] {
        let sent = format!(
            r#"bowerbird_indexer_requests_total{{indexer="tokened",purpose="{purpose}",outcome="ok"}} 2"#
        );
        assert!(scrape.contains(&sent), "{purpose}: {scrape}");
    }
}

/// Once a 429 pauses an Indexer, a search, a `.torrent` fetch and a sign-in each
/// answer rate limited and the site hears nothing more. `/metrics` says when it resumes.
#[tokio::test]
async fn a_paused_indexer_sends_nothing_by_any_path() {
    let recorder = PrometheusRecorder::default();
    let _recorder = metrics::set_default_local_recorder(&recorder);
    let run = Run::new(&[("token", PACED), ("other", SIGN_IN_BUSY)]).await;
    let heard = || run.arrived.load(Ordering::SeqCst);
    let paused = |error: &bowerbird_core::OperationError| {
        assert!(
            error.message.contains("asked Bowerbird to wait"),
            "{error:?}"
        );
    };

    let tokened = run.indexer("tokened");
    let found = tokened.search(&mecanajje()).await.unwrap();
    paused(&tokened.feed_page(None).await.unwrap_err());
    let polled = r#"bowerbird_indexer_requests_total{indexer="tokened",purpose="feed",outcome="rate_limited"} 1"#;
    let sent = recorder.render();
    assert!(sent.contains(polled), "{sent}");
    let gauges = PrometheusRecorder::default();
    run.indexers.set_gauges(Arc::new(gauges.clone())).await;
    let gauges = gauges.render();
    let resumes = (gauges.lines())
        .find_map(|line| {
            let series = r#"bowerbird_rate_limit_resumes_timestamp_seconds{service="tokened"} "#;
            line.strip_prefix(series)?.parse::<i64>().ok()
        })
        .unwrap_or_else(|| panic!("no end of the pause in {gauges}"));
    assert!(resumes > bowerbird_core::date::now_seconds(), "{gauges}");
    let before = heard();
    paused(&tokened.search(&mecanajje()).await.unwrap_err());
    paused(&tokened.fetch_link(&found[0]).await.unwrap_err());
    assert_eq!(heard(), before, "{:?}", run.asked());

    // The 429 answers a request that sent no Access, so no Sign-in hold is set and the
    // second sign-in meets the limit, not the hold.
    let challenged = run.indexer("challenged");
    let before = heard();
    paused(&challenged.feed_page(None).await.unwrap_err());
    assert_eq!(heard(), before + 1, "the first sign-in reached the site");
    let before = heard();
    paused(&challenged.feed_page(None).await.unwrap_err());
    assert_eq!(heard(), before, "the second sign-in stayed home");
}

#[tokio::test]
async fn dropped_listings_are_counted_by_reason() {
    let adapter = GARBAGE.replace(
        "] }",
        r#"#{ name: "Also.Kept", link: "magnet:?xt=urn:btih:4", published_at: "2024-12-06T18:00:00Z" }, ] }"#,
    );
    let run = Run::new(&[("other", adapter.as_str())]).await;
    let page = run.indexer("other").feed_page(None).await.unwrap();
    assert_eq!(page.releases.len(), 2);
    assert_eq!(
        page.dropped,
        BTreeMap::from([(DropReason::NoName, 1), (DropReason::NoPublishedAt, 1)])
    );
}

/// A search page whose last row links off the hosts with the key.
const KEYED_SEARCH: &str = r#"
variables: [{name: api_key, label: API Key, secret: true}]
search: [show]
source: |
  fn search_request(query) {
      #{ url: url(query.url, "keyed", #{ apikey: access("api_key") }),
         headers: #{ "x-api-key": access("api_key") } }
  }
  fn parse(response) {
      let home = response.json().link;
      home.replace("HOST", "127.0.0.1");
      let second = home;
      second.replace("/dl/1", "/dl/2");
      let away = response.json().link;
      away.replace("HOST", "elsewhere.example");
      #{ listings: [
          #{ name: "Mecanajje.S02E05.1080p.WEB-DL-GRP", link: home, seeders: 12 },
          #{ name: "Mecanajje.S02E05.720p.WEB-DL-GRP", link: second },
          #{ name: "Mecanajje.S02E05.2160p.WEB-DL-GRP", link: away },
      ] }
  }
"#;

/// `indexer_test` answers each Listing `parse` gave, the dropped one with its
/// reason and value, and the key only as a marker.
#[tokio::test]
async fn indexer_test_answers_each_listing_with_secrets_as_markers() {
    let run = Run::new(&[("keyed", KEYED_SEARCH)]).await;
    let mut registry = bowerbird_core::Registry::default();
    bowerbird_indexers::register(
        &mut registry,
        &run.indexers,
        &bowerbird_core::EventBus::default(),
        10,
        Arc::new(|_| Box::pin(async {})),
        bowerbird_settings::config::no_source(),
    )
    .unwrap();
    let context = bowerbird_core::CallContext {
        caller: bowerbird_core::Caller::User(bowerbird_core::id::UserId::generate()),
    };
    let input = json!({ "indexer_id": "keyed", "query": mecanajje() });
    let answer = registry.call(context, "indexer_test", input).await.unwrap();

    assert_eq!(answer["releases"].as_array().unwrap().len(), 2, "{answer}");
    assert_eq!(answer["dropped"], json!({ "bad_link": 1 }), "{answer}");
    let listings = answer["listings"].as_array().unwrap();
    let names: Vec<&str> = (listings.iter())
        .map(|listing| listing["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "Mecanajje.S02E05.1080p.WEB-DL-GRP",
            "Mecanajje.S02E05.720p.WEB-DL-GRP",
            "Mecanajje.S02E05.2160p.WEB-DL-GRP",
        ]
    );
    assert_eq!(listings[0]["read"], json!(["name", "link", "seeders"]));
    assert!(listings[0].get("dropped").is_none(), "{answer}");
    let port = Url::parse(&run.url).unwrap().port().unwrap();
    let dropped = &listings[2]["dropped"];
    assert_eq!(dropped["reason"], "bad_link", "{answer}");
    assert_eq!(dropped["field"], "link", "{answer}");
    assert_eq!(
        dropped["value"],
        format!("http://elsewhere.example:{port}/dl/1?passkey=⟦access:api_key:pct⟧")
    );
    let text = answer.to_string();
    assert!(!text.contains(KEY), "{text}");
    assert!(!text.contains(&urlencode(KEY)), "{text}");
}

/// Rule C through the contract: a re-upload under the same name and a renamed torrent
/// are new Releases; without a site id, the id is `ReleaseId::of`.
#[test]
fn a_renamed_torrent_and_a_re_upload_get_new_ids() {
    let indexer = IndexerId::new("tracker");
    let listing = |name: &str, site_id: Option<i64>| Listing {
        name: Some(name.to_owned()),
        link: Some("magnet:?xt=urn:btih:1".to_owned()),
        site_id: site_id.map(SiteText::Number),
        ..Listing::default()
    };
    let contract = Contract {
        indexer_id: &indexer,
        access: &Access::default(),
        hosts: &Hosts::default(),
        plain_params: &[],
        added_dub: None,
        feed: false,
        counted: false,
    };
    let ids: Vec<ReleaseId> = contract
        .check(vec![
            listing("Film.2024.1080p-GRP", Some(1)),
            listing("Film.2024.1080p-GRP", Some(2)),
            listing("Film.2024.1080p.REPACK-GRP", Some(1)),
            listing("Film.2024.1080p-GRP", None),
        ])
        .releases
        .into_iter()
        .map(|release| release.id)
        .collect();
    assert_ne!(ids[0], ids[1], "re-upload");
    assert_ne!(ids[0], ids[2], "renamed");
    assert_eq!(
        ids[3],
        ReleaseId::of(&indexer, "Film.2024.1080p-GRP"),
        "no site id"
    );
}

#[test]
fn a_link_to_an_internal_address_is_dropped() {
    let indexer = IndexerId::new("x");
    let hosts = Hosts::new(["api.tracker.example".to_owned()]);
    let contract = Contract {
        indexer_id: &indexer,
        access: &Access::default(),
        hosts: &hosts,
        plain_params: &[],
        added_dub: None,
        feed: false,
        counted: false,
    };
    let checked = contract.check(vec![
        Listing {
            name: Some("A".to_owned()),
            link: Some("https://api.tracker.example/dl/1".to_owned()),
            ..Listing::default()
        },
        Listing {
            name: Some("B".to_owned()),
            link: Some("http://127.0.0.1:9/dl/2".to_owned()),
            ..Listing::default()
        },
    ]);
    assert_eq!(checked.releases.len(), 1);
    assert_eq!(checked.dropped, BTreeMap::from([(DropReason::BadLink, 1)]));
}

/// https on its usual port on any host; plain http or another port only as the Tracker's
/// own `url` has it. On the Tracker's own host, a link that holds a Secret keeps to that `url`'s
/// scheme and port. A link that holds none goes to any of them.
#[test]
fn hosts_hold_the_scheme_and_port() {
    let hosts =
        |own: &str| Hosts::new(["cdn.example".to_owned()]).with_own(Url::parse(own).unwrap());
    let indexer = IndexerId::new("x");
    let access = Access::default().with("key", KEY);
    let own_only = [
        ("https://site.example:8443/", "https://site.example/dl"),
        ("http://site.example/", "https://site.example/dl"),
        ("http://site.example:81/", "http://site.example/dl"),
        ("http://site.example:81/", "https://site.example/dl"),
    ];
    for (own, url, allowed) in [
        ("https://site.example/", "https://site.example/dl", true),
        ("https://site.example/", "https://cdn.example/dl", true),
        ("https://site.example/", "http://site.example/dl", false),
        ("https://site.example/", "http://cdn.example/dl", false),
        (
            "https://site.example/",
            "https://site.example:8443/dl",
            false,
        ),
        (
            "https://site.example:8443/",
            "https://site.example:8443/dl",
            true,
        ),
        (
            "https://site.example:8443/",
            "https://site.example/dl",
            true,
        ),
        (
            "https://site.example:8443/",
            "https://cdn.example:8443/dl",
            false,
        ),
        ("http://site.example/", "http://cdn.example/dl", true),
        ("http://site.example/", "https://site.example/dl", true),
        ("http://site.example:81/", "http://site.example:81/dl", true),
        (
            "http://site.example:81/",
            "http://site.example:82/dl",
            false,
        ),
        ("http://site.example:81/", "http://site.example/dl", true),
        ("http://site.example:81/", "https://site.example/dl", true),
        ("http://site.example/", "ftp://site.example/dl", false),
    ] {
        let hosts = hosts(own);
        let parsed = Url::parse(url).unwrap();
        assert_eq!(hosts.allow(&parsed), allowed, "{url} for {own}");
        let contract = Contract {
            indexer_id: &indexer,
            access: &access,
            hosts: &hosts,
            plain_params: &[],
            added_dub: None,
            feed: false,
            counted: false,
        };
        let taken = |link: String| {
            let listing = Listing {
                name: Some("A".to_owned()),
                link: Some(link),
                ..Listing::default()
            };
            contract.check(vec![listing]).releases.len() == 1
        };
        let http = parsed.scheme() != "ftp";
        assert_eq!(taken(url.to_owned()), http, "no key: {url} for {own}");
        let keyed = allowed && !own_only.contains(&(own, url));
        assert_eq!(taken(format!("{url}/{KEY}")), keyed, "{url} for {own}");
        // Through a proxy no address can be checked.
        let hosts = hosts.clone().keeping_links(true);
        let contract = Contract {
            hosts: &hosts,
            ..contract
        };
        let listing = Listing {
            name: Some("A".to_owned()),
            link: Some(url.to_owned()),
            ..Listing::default()
        };
        let kept = contract.check(vec![listing]).releases.len() == 1;
        assert_eq!(kept, allowed, "through a proxy: {url} for {own}");
    }
}

#[test]
fn a_link_or_name_past_its_limits_is_dropped() {
    let indexer = IndexerId::new("x");
    let hosts = Hosts::new(["tracker.example".to_owned()]);
    let contract = Contract {
        indexer_id: &indexer,
        access: &Access::default(),
        hosts: &hosts,
        plain_params: &[],
        added_dub: None,
        feed: false,
        counted: false,
    };
    let magnet = "magnet:?xt=urn:btih:000102030405060708090a0b0c0d0e0f10111213";
    let listing = |name: &str, link: String| Listing {
        name: Some(name.to_owned()),
        link: Some(link),
        ..Listing::default()
    };
    let checked = contract.check(vec![
        listing(&"é".repeat(1_000), format!("{magnet}&dn=a b\n")),
        listing(&"é".repeat(1_001), magnet.to_owned()),
        listing("A", format!("{magnet}&dn=a\nb")),
        listing("A", "https://tracker.example/a\rb".to_owned()),
        listing("A", format!("{magnet}&dn={}", "a".repeat(8_192))),
        listing("A", "magnet:?tr=".repeat(700)),
    ]);
    assert_eq!(checked.releases.len(), 1, "{:?}", checked.listings);
    assert_eq!(
        checked.dropped,
        BTreeMap::from([(DropReason::BadName, 1), (DropReason::BadLink, 4)])
    );
}

/// A name is one line of what a person sees; one with nothing to see is dropped.
#[test]
fn a_name_loses_its_control_and_invisible_characters() {
    let indexer = IndexerId::new("x");
    let hosts = Hosts::new(["tracker.example".to_owned()]);
    let contract = Contract {
        indexer_id: &indexer,
        access: &Access::default(),
        hosts: &hosts,
        plain_params: &[],
        added_dub: None,
        feed: false,
        counted: false,
    };
    for (given, kept) in [
        ("Heron.2020.1080p-GROUP", Some("Heron.2020.1080p-GROUP")),
        ("Heron\n2020\t1080p", Some("Heron 2020 1080p")),
        ("He\u{200b}ron\u{202e}.2020\u{feff}", Some("Heron.2020")),
        ("\u{1b}Амели\u{ad} 2001 é", Some("Амели 2001 é")),
        ("\u{200b}\u{7}", None),
    ] {
        let checked = contract.check(vec![Listing {
            name: Some(given.to_owned()),
            link: Some("https://tracker.example/1".to_owned()),
            ..Listing::default()
        }]);
        let name = checked
            .releases
            .first()
            .map(|release| release.name.as_str());
        assert_eq!(name, kept, "{given:?}");
    }
}

/// A key under a name the Adapter's `plain_params` lacks is never stored; the drop
/// shows it as a marker of its name.
#[test]
fn a_link_with_an_unlisted_key_is_dropped_naming_it() {
    let indexer = IndexerId::new("x");
    let hosts = Hosts::new(["tracker.example".to_owned()]);
    let plain = ["id".to_owned()];
    let contract = Contract {
        indexer_id: &indexer,
        access: &Access::default().with("api_key", "made-up-api-key"),
        hosts: &hosts,
        plain_params: &plain,
        added_dub: None,
        feed: false,
        counted: false,
    };
    let listing = |link: &str| Listing {
        name: Some("A".to_owned()),
        link: Some(link.to_owned()),
        ..Listing::default()
    };
    let checked = contract.check(vec![
        listing("https://tracker.example/dl?id=1&apikey=made-up-api-key"),
        listing("https://tracker.example/dl?id=1&passkey=made-up-passkey"),
        listing("https://ada:made-up-password@tracker.example/dl?id=1"),
    ]);
    assert_eq!(checked.releases.len(), 1);
    let drops: Vec<Option<String>> = (checked.listings.iter())
        .filter_map(|listing| listing.dropped.as_ref())
        .map(|dropped| dropped.value.clone())
        .collect();
    assert_eq!(
        drops,
        [
            Some("https://tracker.example/dl?id=1&passkey=⟦access:passkey⟧".to_owned()),
            Some("https://⟦access:userinfo⟧@tracker.example/dl?id=1".to_owned()),
        ]
    );
}

/// A magnet's markers are filled before qBittorrent announces it, so one may only go to a
/// tracker on the Hosts.
#[test]
fn a_magnet_sending_a_marker_off_the_hosts_is_dropped() {
    let indexer = IndexerId::new("x");
    let hosts = Hosts::new(["tracker.example".to_owned()]);
    let access = Access::default().with("passkey", "pk-123");
    let contract = Contract {
        indexer_id: &indexer,
        access: &access,
        hosts: &hosts,
        plain_params: &[],
        added_dub: None,
        feed: false,
        counted: false,
    };
    let magnet = |rest: &str| Listing {
        name: Some("A".to_owned()),
        link: Some(format!("magnet:?xt=urn:btih:0001{rest}")),
        ..Listing::default()
    };
    let checked = contract.check(vec![
        magnet(""),
        magnet("&tr=https%3A%2F%2Ftracker.example%2F⟦access:passkey⟧%2Fannounce"),
        magnet("&tr=https://tracker.example/pk-123/announce&tr=udp://open.example:80"),
        magnet("&tr=https://evil.example/⟦access:passkey⟧/announce"),
        magnet("&tr=https://tracker.example/announce&dn=⟦access:passkey⟧"),
        magnet("&tr=https%3A%2F%2Fevil.example%2Fpk-123"),
        magnet("&tr=https://tracker.example%23@other.example/⟦access:passkey⟧"),
        magnet("&tr=https://tracker.example#@other.example/⟦access:passkey⟧"),
    ]);
    assert_eq!(checked.releases.len(), 3, "{:?}", checked.listings);
    assert_eq!(checked.dropped, BTreeMap::from([(DropReason::BadLink, 5)]));
}

/// A user name may be a word of the Release's name, or letters of its hash. A password never is.
#[test]
fn a_user_name_in_a_magnets_name_or_hash_keeps_the_release() {
    let indexer = IndexerId::new("x");
    let hosts = Hosts::new(["tracker.example".to_owned()]);
    for (case, user_name, password, rest, kept) in [
        ("in the name", "film", "pw-9", "&dn=Made.Up.film.2024", true),
        ("encoded", "my film", "pw-9", "&dn=My%20film%202024", true),
        ("in the hash", "0001", "pw-9", "&dn=A", true),
        ("a password too", "film", "pw-9", "&dn=film.pw-9", false),
        ("a longer password", "film", "film-9", "&dn=A.film-9", false),
        ("one value for both", "film", "film", "&dn=A.film", false),
        (
            "to another host",
            "film",
            "pw-9",
            "&tr=https://evil.example/film",
            false,
        ),
    ] {
        let access = Access::default()
            .with("username", user_name)
            .with("password", password);
        let contract = Contract {
            indexer_id: &indexer,
            access: &access,
            hosts: &hosts,
            plain_params: &[],
            added_dub: None,
            feed: false,
            counted: false,
        };
        let link = format!("magnet:?xt=urn:btih:0001{rest}");
        let checked = contract.check(vec![Listing {
            name: Some("A".to_owned()),
            link: Some(link.clone()),
            ..Listing::default()
        }]);
        let sent = (checked.releases.first())
            .map(|release| access.fill(&release.link).unwrap().expose().to_owned());
        assert_eq!(sent, kept.then_some(link), "{case}: {:?}", checked.listings);
    }
}

#[test]
fn a_date_ahead_of_now_is_now_and_an_info_url_off_the_hosts_is_left_out() {
    let indexer = IndexerId::new("x");
    let hosts = Hosts::new(["tracker.example".to_owned()]);
    let contract = Contract {
        indexer_id: &indexer,
        access: &Access::default(),
        hosts: &hosts,
        plain_params: &[],
        added_dub: None,
        feed: true,
        counted: false,
    };
    let listing = |published_at: &str, info_url: &str| Listing {
        name: Some("A".to_owned()),
        link: Some("magnet:?xt=urn:btih:1".to_owned()),
        published_at: Some(published_at.to_owned()),
        info_url: Some(info_url.to_owned()),
        ..Listing::default()
    };
    let own = "https://tracker.example/t/1";
    let checked = contract.check(vec![
        listing("9999-01-01T00:00:00Z", own),
        listing("2024-12-06T18:43:40Z", "https://other.example/t/1"),
    ]);
    let now = bowerbird_core::date::now_seconds();
    let releases = &checked.releases;
    assert_eq!(releases.len(), 2, "{:?}", checked.listings);
    let at = bowerbird_core::date::seconds(releases[0].published_at.as_deref().unwrap()).unwrap();
    assert!((now - 60..=now).contains(&at), "{releases:?}");
    let ahead = std::collections::HashSet::from([releases[0].id.clone()]);
    assert_eq!(checked.ahead, ahead, "told apart for the cursor");
    assert_eq!(
        releases[1].published_at.as_deref(),
        Some("2024-12-06T18:43:40Z")
    );
    assert_eq!(releases[0].info_url.as_deref(), Some(own));
    assert_eq!(releases[1].info_url, None);
}

#[test]
fn a_category_is_cut_and_a_site_id_past_its_limit_left_out() {
    let indexer = IndexerId::new("x");
    let hosts = Hosts::new(["tracker.example".to_owned()]);
    let contract = Contract {
        indexer_id: &indexer,
        access: &Access::default(),
        hosts: &hosts,
        plain_params: &[],
        added_dub: None,
        feed: false,
        counted: false,
    };
    let listing = |category: String, site_id: String| Listing {
        name: Some("A".to_owned()),
        link: Some("https://tracker.example/1".to_owned()),
        category: Some(category),
        site_id: Some(SiteText::Text(site_id)),
        ..Listing::default()
    };
    let checked = contract.check(vec![
        listing("é".repeat(200), "a".repeat(8_192)),
        listing(format!("Films\n{}", "é".repeat(200)), "a".repeat(8_193)),
    ]);
    let [whole, cut] = &checked.releases[..] else {
        panic!("{checked:?}");
    };
    assert_eq!(whole.category, Some("é".repeat(200)));
    assert_eq!(cut.category, Some(format!("Films{}", "é".repeat(195))));
    assert_eq!(whole.site_id, Some("a".repeat(8_192)));
    assert_eq!(cut.site_id, None);
    assert_eq!(cut.id, ReleaseId::of(&indexer, "A"));
}

/// An unsaved Indexer on the site, with `public-json`; each section of `more` over its own.
fn unsaved(run: &Run, more: Value) -> Value {
    let mut item = json!({ "adapter": "public-json", "url": run.url });
    for (section, fields) in more.as_object().unwrap() {
        match (
            item.get_mut(section).and_then(Value::as_object_mut),
            fields.as_object(),
        ) {
            (Some(own), Some(fields)) => own.extend(fields.clone()),
            _ => {
                item[section] = fields.clone();
            }
        }
    }
    item
}

fn adapter(yaml: &str) -> Value {
    serde_json::to_value(serde_saphyr::from_str::<Adapter>(yaml).unwrap()).unwrap()
}

/// The site always offers a next search page; one turn per 200 ms with no burst.
#[tokio::test]
async fn an_unsaved_indexer_sends_one_page_under_its_rate_limit() {
    let run = Run::new(&[]).await;
    let mut events = run.bus.subscribe();
    let input = json!({
        "indexer_id": "draft",
        "tracker": unsaved(&run, json!({
            "pages_per_search": 5, "rate_limit": { "calls": "300/m", "at_once": 1 },
        })),
        "query": serde_json::to_value(mecanajje()).unwrap(),
    });
    let started = Instant::now();
    let first = run.call("indexer_test", input.clone()).await.unwrap();
    assert_eq!(first["releases"].as_array().unwrap().len(), 1, "{first}");
    assert_eq!(run.arrived.load(Ordering::SeqCst), 1, "{:?}", run.asked());
    run.call("indexer_test", input).await.unwrap();
    assert!(started.elapsed() >= Duration::from_millis(200));
    assert_eq!(run.arrived.load(Ordering::SeqCst), 2);

    let kept = run
        .call("indexer_response", json!({ "indexer_id": "draft" }))
        .await
        .unwrap();
    let kept = kept["responses"].as_array().unwrap();
    assert_eq!(kept.len(), 2);
    assert_eq!(kept[0]["function"], "search_request");
    assert!(run.indexers.get(&IndexerId::new("draft")).is_none());
    assert!(events.try_recv().is_err(), "no event");
}

/// BEHAVIORS 9.7: a test sends a saved Tracker's Secrets to its own site only.
#[tokio::test]
async fn a_test_sends_no_stored_secret_to_another_site() {
    let run = Run::new(&[]).await;
    let input = json!({
        "indexer_id": "public",
        "tracker": unsaved(&run, json!({
            "url": "http://127.0.0.1:1/", "passkey": "tracker.public.passkey",
        })),
        "feed": true,
    });
    let answer = run.call("indexer_test", input).await.unwrap();
    assert_eq!(answer["errors"][0]["field"], "tracker.passkey", "{answer}");
    assert_eq!(run.arrived.load(Ordering::SeqCst), 0);
}

/// `public` is saved with one call a day; the unsaved one's own Rate limit does not apply.
#[tokio::test]
async fn an_unsaved_indexer_calls_a_saved_indexers_quota() {
    let run = Run::paced(
        &[],
        json!({"calls": "6000/m", "at_once": 100, "daily": "1/d"}),
    )
    .await;
    let input = json!({
        "indexer_id": "public",
        "tracker": unsaved(&run, json!({ "rate_limit": { "calls": "6000/m", "at_once": 100 } })),
        "feed": true,
    });
    run.call("indexer_test", input.clone()).await.unwrap();
    let error = run.call("indexer_test", input).await.unwrap_err();
    assert!(
        error.message.contains("daily quota of 1 spent"),
        "{error:?}"
    );
    assert_eq!(run.arrived.load(Ordering::SeqCst), 1);
}

/// A Tracker says when its spent quota resets, which the engine reads before it
/// starts a search.
#[tokio::test]
async fn a_spent_quota_says_when_it_resets() {
    let run = Run::paced(
        &[],
        json!({"calls": "6000/m", "at_once": 100, "daily": "1/d"}),
    )
    .await;
    let public = run.indexer("public");
    assert_eq!(public.quota_resets_at().await, None, "a call left");
    public.feed_page(None).await.unwrap();
    let day = 24 * 60 * 60;
    let midnight = (bowerbird_core::date::now_seconds() / day + 1) * day;
    assert_eq!(public.quota_resets_at().await, Some(midnight));
}

#[tokio::test]
async fn an_unsaved_adapter_whose_hosts_omit_the_site_fails_before_sending() {
    let run = Run::new(&[]).await;
    let error = run
        .call(
            "indexer_test",
            json!({
                "indexer_id": "draft",
                "tracker": unsaved(&run, json!({})),
                "adapter": adapter(OTHER_HOST),
                "feed": true,
            }),
        )
        .await
        .unwrap_err();
    assert!(
        error
            .message
            .contains("elsewhere.example, which is not one of its hosts"),
        "{error:?}"
    );
    assert_eq!(run.arrived.load(Ordering::SeqCst), 0);
}

/// `key` is set but another's; `tracker.draft.key` is under its own id and saved, but no
/// Tracker is.
#[tokio::test]
async fn an_unsaved_indexer_is_sent_only_the_values_given_with_it() {
    let run = Run::new(&[]).await;
    let keyed = |secret: &str, secrets: Value| {
        json!({
            "indexer_id": "draft",
            "tracker": unsaved(&run, json!({ "api_key": secret })),
            "adapter": adapter(KEYED),
            "feed": true,
            "secrets": secrets,
        })
    };
    let own = "tracker.draft.key";
    for (input, error) in [
        (
            keyed("key", json!({})),
            json!({
                "field": "tracker.api_key",
                "message": "Secret key is not for this item. Its name must start with tracker.draft.",
            }),
        ),
        (
            keyed(own, json!({})),
            json!({
                "field": "tracker.api_key",
                "message": "saved secret tracker.draft.key not sent: only a saved tracker's secrets are sent. Give its value in `secrets`, or save first",
                "cause": { "code": "secret_not_sent" },
            }),
        ),
        (
            keyed(own, json!({ own: KEY, "tracker.draft.other": "x" })),
            json!({
                "field": "secrets.tracker.draft.other",
                "message": "the tracker names no such secret",
            }),
        ),
    ] {
        let refused = run.call("indexer_test", input).await.unwrap();
        assert_eq!(refused["errors"], json!([error]));
    }
    assert_eq!(run.arrived.load(Ordering::SeqCst), 0);

    let page = run
        .call("indexer_test", keyed(own, json!({ own: KEY })))
        .await
        .unwrap();
    assert_eq!(page["releases"].as_array().unwrap().len(), 1, "{page}");
    let asked = run.asked.lock().unwrap().clone();
    assert_eq!(asked[0].2.as_deref(), Some(KEY), "the site got the key");
    let kept = run
        .call("indexer_response", json!({ "indexer_id": "draft" }))
        .await
        .unwrap();
    let request = kept["responses"][0]["request"].to_string();
    assert!(request.contains("⟦access:api_key⟧"), "{request}");
    assert!(!request.contains(KEY), "{request}");
}

/// The saved `keyed` names Secret `key` and reaches 127.0.0.1 alone.
#[tokio::test]
async fn a_saved_secret_goes_only_where_its_saved_tracker_does() {
    let run = Run::new(&[("keyed", KEYED)]).await;
    let saved = json!({ "indexer_id": "keyed", "feed": true });
    run.call("indexer_test", saved).await.unwrap();
    let same = json!({ "indexer_id": "keyed", "feed": true, "adapter": adapter(KEYED) });
    run.call("indexer_test", same).await.unwrap();
    assert_eq!(run.arrived.load(Ordering::SeqCst), 2);

    let mut wider = adapter(KEYED);
    wider["hosts"] = json!(["localhost"]);
    let own = "tracker.keyed.key";
    let moved = |url: &str, more: Value| {
        let mut tracker = json!({ "adapter": "keyed", "url": url, "api_key": own });
        tracker
            .as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        tracker
    };
    let elsewhere = run.url.replace("127.0.0.1", "localhost");
    let proxied = moved(&run.url, json!({ "proxy": "http://127.0.0.1:1" }));
    let usual_port = moved("http://127.0.0.1/", json!({}));
    for (part, why) in [
        (json!({ "adapter": wider }), "does not reach localhost"),
        (
            json!({ "tracker": moved(&elsewhere, json!({})) }),
            "does not reach http://localhost:",
        ),
        (
            json!({ "tracker": usual_port }),
            "does not reach http://127.0.0.1",
        ),
        (json!({ "tracker": proxied }), "uses another proxy"),
    ] {
        let mut input = json!({ "indexer_id": "keyed", "feed": true });
        input
            .as_object_mut()
            .unwrap()
            .extend(part.as_object().unwrap().clone());
        let refused = run.call("indexer_test", input).await.unwrap();
        let message = refused["errors"][0]["message"].as_str().unwrap_or_default();
        assert!(
            message.contains("not sent") && message.contains(why),
            "{part}: {refused}"
        );
    }
    assert_eq!(run.arrived.load(Ordering::SeqCst), 2, "nothing left");

    let given = json!({
        "indexer_id": "keyed", "feed": true,
        "tracker": moved(&elsewhere, json!({})), "secrets": { own: KEY },
    });
    // The page links to 127.0.0.1, which that Tracker does not reach.
    let error = run.call("indexer_test", given).await.unwrap_err();
    assert!(error.message.contains("bad_link"), "{error:?}");
    assert_eq!(run.arrived.load(Ordering::SeqCst), 3, "sent as given");
}

/// The Tracker's own host at another port: no request, session or link takes a Secret there.
#[tokio::test]
async fn a_secret_goes_to_its_trackers_own_port_only() {
    let ported = |yaml: &str| yaml.replace("url(feed.url, ", "url(\"http://127.0.0.1/\", ");
    let run = Run::new(&[
        ("keyed", &ported(KEYED)),
        ("token", &ported(TOKENED)),
        ("other", KEYED),
    ])
    .await;
    let not_the_address = "http://127.0.0.1, which is not the tracker's address";
    for id in ["keyed", "tokened"] {
        let error = run.indexer(id).feed_page(None).await.unwrap_err();
        assert!(error.message.contains(not_the_address), "{id}: {error:?}");
    }

    let indexer = run.indexer("other");
    let mut release = indexer.feed_page(None).await.unwrap().releases.remove(0);
    let arrived = run.arrived.load(Ordering::SeqCst);
    let access = Access::default().with("api_key", KEY);
    for link in [
        format!("http://127.0.0.1/file?k={KEY}"),
        // Its key would go in a header.
        "http://127.0.0.1/file".to_owned(),
    ] {
        release.link = DownloadLink::marked(&link, &access);
        let error = indexer.fetch_link(&release).await.unwrap_err();
        assert!(error.message.contains(not_the_address), "{error:?}");
    }
    assert_eq!(run.arrived.load(Ordering::SeqCst), arrived);
}

#[tokio::test]
async fn an_unsaved_indexers_feed_page_comes_back() {
    let run = Run::new(&[]).await;
    let feed = json!({ "indexer_id": "draft", "tracker": unsaved(&run, json!({})), "feed": true });
    let page = run.call("indexer_test", feed).await.unwrap();
    let names: Vec<&str> = (page["releases"].as_array().unwrap().iter())
        .map(|release| release["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "Mecanajje.S02E05.1080p.WEB-DL-GRP",
            "The.Vuxmor.1999.2160p.UHD.BluRay-GRP"
        ]
    );
    assert_eq!(page["listings"].as_array().unwrap().len(), 2, "{page}");
    assert_eq!(run.asked(), [r#"torrents {"limit": "50", "page": "1"}"#]);

    let both = json!({
        "indexer_id": "public",
        "feed": true,
        "query": serde_json::to_value(mecanajje()).unwrap(),
    });
    let error = run.call("indexer_test", both).await.unwrap_err();
    assert!(
        error.message.contains("query") && error.message.contains("feed"),
        "{error:?}"
    );
}

#[tokio::test]
async fn a_saved_indexers_feed_page_not_newest_first_fails_as_the_poll_does() {
    let run = Run::new(&[("other", UNSORTED)]).await;
    let feed = json!({ "indexer_id": "other", "feed": true });
    let error = run.call("indexer_test", feed).await.unwrap_err();
    assert!(
        error
            .message
            .contains("Feed not newest first: Newer.2024.1080p is newer than the listing above it"),
        "{error:?}"
    );
}

/// A look at a site no Adapter reads yet: one GET, no redirect followed, on the site's own
/// host whatever the path says.
#[tokio::test]
async fn a_look_needs_no_adapter_and_never_leaves_the_site() {
    let run = Run::new(&[]).await;
    let look = |path: &str| {
        json!({
            "indexer_id": "draft",
            "tracker": { "adapter": "not-written-yet", "url": run.url },
            "look": path,
        })
    };
    let newest = async || {
        let input = json!({ "indexer_id": "draft", "index": 0 });
        run.call("indexer_response", input).await.unwrap()["responses"][0].clone()
    };
    run.call("indexer_test", look("hop/away")).await.unwrap();
    let kept = newest().await;
    assert_eq!(kept["response"]["status"], 302, "{kept}");
    assert_eq!(run.asked(), ["hop away {}"], "the redirect is not followed");

    let elsewhere = run.url.replace("127.0.0.1", "localhost");
    for path in [
        format!("{elsewhere}file"),
        format!("//{}file", elsewhere.trim_start_matches("http://")),
        format!("@{}file", elsewhere.trim_start_matches("http://")),
    ] {
        run.call("indexer_test", look(&path)).await.unwrap();
        let kept = newest().await;
        assert_eq!(kept["response"]["status"], 404, "{path}: {kept}");
    }
    assert_eq!(run.asked().len(), 1, "no other host was asked");
    assert_eq!(run.arrived.load(Ordering::SeqCst), 4, "the site got each");

    let mut keyed = look("keyed");
    keyed["secrets"] = json!({ "tracker.draft.key": KEY });
    let refused = run.call("indexer_test", keyed).await.unwrap();
    assert_eq!(refused["errors"][0]["field"], "secrets.tracker.draft.key");

    let mut both = look("");
    both["feed"] = json!(true);
    let error = run.call("indexer_test", both).await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::InvalidInput, "{error:?}");
    assert_eq!(run.arrived.load(Ordering::SeqCst), 4, "nothing more left");
}

/// With an Adapter, a look goes as its requests do: signed in, and a marker in it filled.
#[tokio::test]
async fn a_look_with_an_adapter_is_signed_in_and_fills_a_marker() {
    let run = Run::new(&[("token", TOKENED), ("keyed", KEYED)]).await;
    let signed = json!({ "indexer_id": "tokened", "look": "signed" });
    run.call("indexer_test", signed).await.unwrap();
    let cookie = run.asked.lock().unwrap().last().unwrap().2.clone();
    assert_eq!(
        cookie,
        Some(format!("fk={TOKEN}; sid=signed-in-session")),
        "the session goes with it"
    );

    let keyed = json!({ "indexer_id": "keyed", "look": "keyed?apikey=⟦access:api_key:pct⟧" });
    run.call("indexer_test", keyed).await.unwrap();
    let sent = run.asked.lock().unwrap().last().unwrap().1.clone();
    assert_eq!(sent["apikey"], KEY);
}

/// Its page links to a torrent file with a key of the site's own, read off the page.
const LINK_KEYED: &str = r#"
variables: [{name: api_key, label: API Key, secret: true, optional: true}]
link_access: [passkey]
source: |
  fn feed_request(feed) { #{ url: url(feed.url, "linked") } }
  fn parse(response) {
      #{ listings: [#{ name: "Film.2024.1080p-GRP", link: response.body,
                       published_at: "2024-12-06T18:43:40Z" }] }
  }
"#;

/// A stored link names a key learned from the site; a look by someone else's rules, at the
/// saved Tracker's own address, leaves what was learned.
#[tokio::test]
async fn a_look_as_another_tracker_keeps_the_learned_link_keys() {
    let run = Run::new(&[("other", LINK_KEYED)]).await;
    let other = run.indexer("other");
    let page = other.feed_page(None).await.unwrap();
    let release = &page.releases[0];
    assert!(
        release.link.as_str().contains("⟦access:passkey"),
        "{release:?}"
    );
    for (case, adapter) in [
        ("an unknown adapter", "not-written-yet"),
        ("another adapter", "public-json"),
        ("its adapter, no key", "other"),
    ] {
        let look = json!({
            "indexer_id": "other",
            "tracker": { "adapter": adapter, "url": run.url },
            "look": "file",
        });
        let answer = run.call("indexer_test", look).await.unwrap();
        assert!(answer.get("errors").is_none(), "{case}: {answer}");
        let fetched = other.fetch_link(release).await;
        assert!(fetched.is_ok(), "{case}: {:?}", fetched.err());
    }
}

/// A look spends the saved Tracker's quota, as a Feed page does.
#[tokio::test]
async fn a_look_counts_against_the_quota() {
    let run = Run::paced(
        &[],
        json!({"calls": "6000/m", "at_once": 100, "daily": "1/d"}),
    )
    .await;
    let look = json!({ "indexer_id": "public", "look": "file" });
    run.call("indexer_test", look.clone()).await.unwrap();
    let error = run.call("indexer_test", look).await.unwrap_err();
    assert!(
        error.message.contains("daily quota of 1 spent"),
        "{error:?}"
    );
    assert_eq!(run.arrived.load(Ordering::SeqCst), 1);
}

/// One answer of several, and a part of its body counted in characters: the body starts with a
/// marker's `⟦`, three bytes long.
#[tokio::test]
async fn a_held_answer_is_read_one_at_a_time_and_in_parts() {
    let run = Run::new(&[]).await;
    for path in ["echo", "file"] {
        let look = json!({ "indexer_id": "public", "look": path });
        run.call("indexer_test", look).await.unwrap();
    }
    let bodies = async |more: Value| -> Result<Vec<String>, OperationError> {
        let mut input = json!({ "indexer_id": "public" });
        (input.as_object_mut().unwrap()).extend(more.as_object().unwrap().clone());
        let answer = run.call("indexer_response", input).await?;
        let all = answer["responses"].as_array().unwrap().iter();
        Ok(all
            .map(|one| one["response"]["body"].as_str().unwrap().to_owned())
            .collect())
    };
    let whole = bodies(json!({})).await.unwrap();
    assert_eq!(whole.len(), 2);
    let echoed: Vec<char> = whole[1].chars().collect();
    let end = echoed.len();
    for (more, expected) in [
        (json!({"index": 0}), vec![whole[0].clone()]),
        (json!({"index": 1}), vec![whole[1].clone()]),
        (
            json!({"index": 1, "offset": 1, "length": 4}),
            vec![echoed[1..5].iter().collect()],
        ),
        (
            json!({"index": 1, "offset": end - 3, "length": 10}),
            vec![echoed[end - 3..].iter().collect()],
        ),
        (json!({"index": 1, "offset": end + 1}), vec![String::new()]),
        (json!({"length": 0}), vec![String::new(), String::new()]),
    ] {
        assert_eq!(bodies(more.clone()).await.unwrap(), expected, "{more}");
    }
    let error = bodies(json!({"index": 2})).await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::NotFound, "{error:?}");
}
