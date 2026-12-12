//! Stub sites: the Torznab Stub's catalogue and Feed in the shapes real trackers use, for
//! Indexer scripts to be written against. `/sites/rpc` is a JSON-RPC API with an API key,
//! `/sites/rss/<passkey>` an RSS feed with a JSON search beside it, `/sites/public` plain
//! JSON with magnets and no sign-in; `/sites/form` and `/sites/cookie` sign in
//! ([`crate::sign_in_sites`]). `/fault/<fault>/sites/...` answers the same calls
//! misbehaving: see [`SiteFault`]. stubs.md has the table of shapes.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use jiff::Timestamp;
use serde_json::{Map, Value, json};
use url::form_urlencoded;

use crate::magnet::Magnet;
use crate::sign_in_sites::SiteSessions;
use crate::torrent_file::torrent_file;
use crate::torznab::{StubRelease, TorznabStub, escape, host};

/// The only API key `/sites/rpc` takes: a fixed test value.
pub const SITE_API_KEY: &str = "stub-api-key-0123456789abcdef";
/// The only passkey `/sites/rss` takes: a fixed test value.
pub const SITE_PASSKEY: &str = "stub-passkey-0123456789abcdef";

const RPC_PAGE: usize = 10;
const RPC_MAX: usize = 100;
const RSS_FEED: usize = 50;
const RSS_SEARCH_PAGE: usize = 25;
const PUBLIC_PAGE: usize = 20;
const PUBLIC_MAX: usize = 50;

/// A way a Stub site misbehaves, chosen by the `/fault/<fault>` before `/sites` in an
/// Indexer's `url`, so a Config file picks it and the Stubs keep no switch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SiteFault {
    /// `signed-out`: the right key is refused as a wrong one is.
    SignedOut,
    /// `reshaped`: answers in a changed shape, as after a site update.
    Reshaped,
    /// `empty`: every Feed page and search is empty.
    Empty,
    /// `unlinked`: three Listings in four have no link, as when a site hides them from a
    /// signed-out visitor. Public site only.
    Unlinked,
    /// `expired`: the first session the form site opens under it ends after one page, as
    /// one left open overnight does.
    Expired,
    /// `second-factor`: the form site asks for a code from an authenticator app after
    /// the password.
    SecondFactor,
    /// `slow-<seconds>`: answers after that long.
    Slow(Duration),
}

impl SiteFault {
    fn parse(word: &str) -> Option<Self> {
        match word {
            "signed-out" => Some(Self::SignedOut),
            "reshaped" => Some(Self::Reshaped),
            "empty" => Some(Self::Empty),
            "unlinked" => Some(Self::Unlinked),
            "expired" => Some(Self::Expired),
            "second-factor" => Some(Self::SecondFactor),
            _ => word
                .strip_prefix("slow-")
                .and_then(|seconds| seconds.parse().ok())
                .map(|seconds| Self::Slow(Duration::from_secs(seconds))),
        }
    }
}

pub(crate) struct Sites {
    stub: Arc<TorznabStub>,
    /// Every torrent a site listed, by its id: the only ones a link fetches.
    listed: Mutex<HashMap<u64, Magnet>>,
    pub(crate) sessions: SiteSessions,
}

pub(crate) fn router(stub: Arc<TorznabStub>, sessions: SiteSessions) -> Router {
    let sites = Router::new()
        .route("/sites/rpc", post(rpc))
        .route("/sites/rpc/torrents/{id}", get(rpc_download))
        .route("/sites/rss/search", get(rss_search))
        .route("/sites/rss/download/{id}/{passkey}", get(rss_download))
        .route("/sites/rss/{passkey}", get(rss_feed))
        .route("/sites/public/torrents", get(public_torrents))
        .route("/sites/public/torrent/{id}", get(public_download))
        .merge(crate::sign_in_sites::routes());
    let faulty = Router::new().nest("/fault/{fault}", sites.clone());
    let linked = Router::new().nest("/links/{links}", sites.clone());
    sites
        .merge(faulty)
        .merge(linked)
        .with_state(Arc::new(Sites {
            stub,
            listed: Mutex::default(),
            sessions,
        }))
}

/// One call's fault or link answer, and the base its links start from, which keeps them.
pub(crate) struct Ask {
    fault: Option<SiteFault>,
    /// `/links/torrent/sites/...`: a link answers with a torrent file, not a redirect to
    /// a magnet.
    torrent_files: bool,
    pub(crate) base: String,
}

impl Ask {
    /// `Err` is the answer for an unknown fault; a slow fault has waited out on `Ok`.
    pub(crate) async fn new(
        path: &HashMap<String, String>,
        headers: &HeaderMap,
    ) -> Result<Self, Response> {
        let host = host(headers);
        if let Some(links) = path.get("links") {
            if links != "torrent" {
                let answer = format!("no such link answer: {links}");
                return Err((StatusCode::NOT_FOUND, answer).into_response());
            }
            return Ok(Self {
                fault: None,
                torrent_files: true,
                base: format!("http://{host}/links/torrent"),
            });
        }
        let Some(word) = path.get("fault") else {
            return Ok(Self {
                fault: None,
                torrent_files: false,
                base: format!("http://{host}"),
            });
        };
        let Some(fault) = SiteFault::parse(word) else {
            return Err((StatusCode::NOT_FOUND, format!("no such fault: {word}")).into_response());
        };
        if let SiteFault::Slow(wait) = fault {
            tokio::time::sleep(wait).await;
        }
        Ok(Self {
            fault: Some(fault),
            torrent_files: false,
            base: format!("http://{host}/fault/{word}"),
        })
    }

    pub(crate) fn is(&self, fault: SiteFault) -> bool {
        self.fault == Some(fault)
    }

    /// Takes `key` unless it is wrong or the site has signed us out.
    fn takes(&self, key: Option<&str>, right: &str) -> bool {
        key == Some(right) && !self.is(SiteFault::SignedOut)
    }
}

/// What a site lists: a page of Releases and how many there are in all.
pub(crate) struct Found {
    pub(crate) releases: Vec<StubRelease>,
    pub(crate) total: usize,
}

impl Sites {
    pub(crate) fn feed(&self, ask: &Ask, offset: usize, limit: usize) -> Found {
        if ask.is(SiteFault::Empty) {
            return Found::none();
        }
        Found {
            releases: self.stub.feed_page(offset, limit),
            total: self.stub.feed_total(),
        }
    }

    pub(crate) fn search(
        &self,
        ask: &Ask,
        mode: &str,
        params: &HashMap<String, String>,
        offset: usize,
        limit: usize,
    ) -> Found {
        if ask.is(SiteFault::Empty) {
            return Found::none();
        }
        let found = self.stub.found(mode, params);
        Found {
            total: found.len(),
            releases: found.into_iter().skip(offset).take(limit).collect(),
        }
    }

    /// The listed torrent's id and magnet; its link fetches it from now on.
    pub(crate) fn list(&self, release: &StubRelease) -> (u64, Magnet) {
        let magnet = Magnet::new(
            &release.name,
            release.bytes,
            release.files.clone(),
            release.pack,
        );
        // The hash is the name's SHA-1, so the same Release always gets the same id.
        let id = magnet
            .hash
            .get(..15)
            .and_then(|hex| u64::from_str_radix(hex, 16).ok())
            .unwrap_or_default();
        if let Ok(mut listed) = self.listed.lock() {
            listed.insert(id, magnet.clone());
        }
        (id, magnet)
    }

    /// The listed torrent with a tracker carrying `key` when there is one: a redirect to
    /// its magnet, as the Torznab Stub's passkey links answer, or its torrent file.
    pub(crate) fn download(&self, ask: &Ask, id: &str, key: Option<&str>) -> Response {
        let magnet = id
            .parse::<u64>()
            .ok()
            .and_then(|id| self.listed.lock().ok()?.get(&id).cloned());
        let Some(magnet) = magnet else {
            return (StatusCode::NOT_FOUND, "no such torrent").into_response();
        };
        let tracker = key.map(|key| format!("{}/announce/{key}", ask.base));
        if ask.torrent_files {
            let file = torrent_file(&magnet, tracker.as_deref());
            return ([(header::CONTENT_TYPE, "application/x-bittorrent")], file).into_response();
        }
        let mut location = magnet.link();
        if let Some(tracker) = tracker {
            let tracker: String = form_urlencoded::byte_serialize(tracker.as_bytes()).collect();
            location = format!("{location}&tr={tracker}");
        }
        (StatusCode::FOUND, [(header::LOCATION, location)]).into_response()
    }
}

impl Found {
    fn none() -> Self {
        Self {
            releases: Vec::new(),
            total: 0,
        }
    }
}

/// When a Release came out: to the second in the Feed, at noon UTC on its day otherwise.
pub(crate) fn published(release: &StubRelease) -> Timestamp {
    release.published_at.unwrap_or_else(|| {
        let days = (release.published)
            .since(jiff::civil::Date::constant(1970, 1, 1))
            .map_or(0, |span| i64::from(span.get_days()));
        Timestamp::from_second(days * 86_400 + 12 * 3600).unwrap_or_default()
    })
}

pub(crate) fn category(release: &StubRelease) -> &'static str {
    match release.category {
        5070 => "TV/Anime",
        5000..6000 => "TV",
        _ => "Movies",
    }
}

pub(crate) fn leechers(release: &StubRelease) -> u32 {
    release.seeders / 4
}

/// What a search asks, in the Torznab Stub's terms: the text, then the ids.
pub(crate) fn search_params(
    q: String,
    ids: [(&str, Option<String>); 3],
) -> HashMap<String, String> {
    let mut params = HashMap::from([("q".to_owned(), q.trim().to_owned())]);
    for (key, value) in ids {
        if let Some(value) = value.filter(|value| !value.is_empty()) {
            params.insert(key.to_owned(), value);
        }
    }
    params
}

/// No text and no id: the Feed.
pub(crate) fn is_feed(params: &HashMap<String, String>) -> bool {
    params.values().all(|value| value.is_empty())
}

/// `page` counted from 1, as these sites do.
pub(crate) fn page_offset(page: Option<&String>, size: usize) -> usize {
    let page: usize = page.and_then(|p| p.parse().ok()).unwrap_or(1).max(1);
    (page - 1).saturating_mul(size)
}

// JSON-RPC: `{"method": "getTorrents", "params": [api_key, filter, limit, offset]}`.

async fn rpc(
    State(sites): State<Arc<Sites>>,
    Path(path): Path<HashMap<String, String>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let ask = match Ask::new(&path, &headers).await {
        Ok(ask) => ask,
        Err(answer) => return answer,
    };
    let Ok(request) = serde_json::from_slice::<Value>(&body) else {
        return rpc_error(&Value::Null, -32700, "Parse error");
    };
    let id = request.get("id").cloned().unwrap_or(Value::Null);
    if request.get("method").and_then(Value::as_str) != Some("getTorrents") {
        return rpc_error(&id, -32601, "Method not found");
    }
    let params = request.get("params").and_then(Value::as_array);
    let param = |n: usize| params.and_then(|params| params.get(n));
    if !ask.takes(param(0).and_then(Value::as_str), SITE_API_KEY) {
        return rpc_error(&id, -32001, "Invalid API Key");
    }
    let empty = Map::new();
    let filter = param(1).and_then(Value::as_object).unwrap_or(&empty);
    let text = |key: &str| filter.get(key).and_then(text);
    let limit = (param(2).and_then(number)).unwrap_or(RPC_PAGE).min(RPC_MAX);
    let offset = param(3).and_then(number).unwrap_or(0);
    let q = format!(
        "{} {}",
        text("search").unwrap_or_default(),
        text("name").unwrap_or_default()
    );
    let params = search_params(
        q,
        [
            ("imdbid", text("imdb")),
            ("tmdbid", text("tmdb")),
            ("tvdbid", text("tvdb")),
        ],
    );
    let found = if is_feed(&params) {
        sites.feed(&ask, offset, limit)
    } else {
        let mode = match text("category").as_deref() {
            Some("Movie") => "movie",
            Some("Episode" | "Season") => "tvsearch",
            _ => "search",
        };
        sites.search(&ask, mode, &params, offset, limit)
    };
    let torrents = found
        .releases
        .iter()
        .map(|release| rpc_torrent(&sites, &ask, release));
    let torrents = if ask.is(SiteFault::Reshaped) {
        Value::Array(torrents.map(|(_, torrent)| torrent).collect())
    } else {
        Value::Object(torrents.collect())
    };
    axum::Json(json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": {"results": found.total.to_string(), "torrents": torrents},
    }))
    .into_response()
}

/// A torrent as a JSON-RPC tracker gives it: every number a string, times in Unix seconds.
fn rpc_torrent(sites: &Sites, ask: &Ask, release: &StubRelease) -> (String, Value) {
    let (id, magnet) = sites.list(release);
    let kind = match release.category {
        2000..3000 => "Movie",
        _ if !release.files.is_empty() => "Season",
        _ => "Episode",
    };
    let time = published(release);
    let time = if ask.is(SiteFault::Reshaped) {
        json!(time.to_string())
    } else {
        json!(time.as_second().to_string())
    };
    let torrent = json!({
        "TorrentID": id.to_string(),
        "ReleaseName": release.name,
        "Category": kind,
        "Size": release.bytes.to_string(),
        "Seeders": release.seeders.to_string(),
        "Leechers": leechers(release).to_string(),
        "Time": time,
        "InfoHash": magnet.hash.to_uppercase(),
        "ImdbID": release.ids.imdb.map(|imdb| imdb.trim_start_matches("tt").to_owned()),
        "TmdbID": release.ids.tmdb.map(|tmdb| tmdb.to_string()),
        "TvdbID": release.ids.tvdb.map(|tvdb| tvdb.to_string()),
        "DownloadURL": format!("{}/sites/rpc/torrents/{id}?torrent_pass={SITE_API_KEY}", ask.base),
    });
    (id.to_string(), torrent)
}

fn rpc_error(id: &Value, code: i64, message: &str) -> Response {
    axum::Json(json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {"code": code, "message": message},
    }))
    .into_response()
}

/// A string or a number, as text.
fn text(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

fn number(value: &Value) -> Option<usize> {
    text(value)?.parse().ok()
}

async fn rpc_download(
    State(sites): State<Arc<Sites>>,
    Path(path): Path<HashMap<String, String>>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let ask = match Ask::new(&path, &headers).await {
        Ok(ask) => ask,
        Err(answer) => return answer,
    };
    let key = query.get("torrent_pass").map(String::as_str);
    if !ask.takes(key, SITE_API_KEY) {
        return (StatusCode::FORBIDDEN, "bad torrent_pass").into_response();
    }
    sites.download(&ask, path.get("id").map_or("", String::as_str), key)
}

// RSS with the passkey in the path, and a JSON search beside it.

/// What a passkey site answers a wrong passkey with: an HTML page, status 200.
fn rss_refused() -> Response {
    (
        [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
        "<!DOCTYPE html>\n<html><head><title>Error</title></head>\n<body><h1>Error</h1>\n\
         <p>Invalid passkey. Re-download the RSS link from your profile.</p></body></html>\n",
    )
        .into_response()
}

async fn rss_feed(
    State(sites): State<Arc<Sites>>,
    Path(path): Path<HashMap<String, String>>,
    headers: HeaderMap,
) -> Response {
    let ask = match Ask::new(&path, &headers).await {
        Ok(ask) => ask,
        Err(answer) => return answer,
    };
    let passkey = path.get("passkey").map(String::as_str);
    if !ask.takes(passkey, SITE_PASSKEY) {
        return rss_refused();
    }
    let found = sites.feed(&ask, 0, RSS_FEED);
    let items: Vec<RssItem> = (found.releases.iter())
        .map(|release| {
            let (id, _) = sites.list(release);
            RssItem {
                link: format!("{}/sites/rss/download/{id}/{SITE_PASSKEY}", ask.base),
                id,
                release,
            }
        })
        .collect();
    let (content_type, body) = if ask.is(SiteFault::Reshaped) {
        ("application/atom+xml", atom(&items))
    } else {
        ("application/rss+xml", rss(&items))
    };
    ([(header::CONTENT_TYPE, content_type)], body).into_response()
}

struct RssItem<'a> {
    id: u64,
    link: String,
    release: &'a StubRelease,
}

fn rss_description(release: &StubRelease) -> String {
    let gib = release.bytes as f64 / (1024.0 * 1024.0 * 1024.0);
    let mut text = format!(
        "Category: {} | Size: {gib:.2} GB | Seeders: {} | Leechers: {}",
        category(release),
        release.seeders,
        leechers(release)
    );
    if let Some(imdb) = release.ids.imdb {
        let _ = write!(text, " | IMDb: {imdb}");
    }
    text
}

fn rss(items: &[RssItem]) -> String {
    let mut body = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<rss version=\"2.0\">\n<channel>\n\
         <title>bowerbird-stubs rss</title>\n",
    );
    for item in items {
        let link = escape(&item.link);
        let _ = write!(
            body,
            "<item>\n<title>{name}</title>\n<link>{link}</link>\n\
             <guid isPermaLink=\"false\">{id}</guid>\n<pubDate>{date}</pubDate>\n\
             <category>{category}</category>\n<description>{description}</description>\n\
             <enclosure url=\"{link}\" length=\"{bytes}\" type=\"application/x-bittorrent\" />\n\
             </item>\n",
            name = escape(&item.release.name),
            id = item.id,
            date = published(item.release).strftime("%a, %d %b %Y %H:%M:%S +0000"),
            category = category(item.release),
            description = escape(&rss_description(item.release)),
            bytes = item.release.bytes,
        );
    }
    body.push_str("</channel>\n</rss>\n");
    body
}

/// The reshaped Feed: Atom, as a site that changed its feed software serves.
fn atom(items: &[RssItem]) -> String {
    let mut body = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <feed xmlns=\"http://www.w3.org/2005/Atom\">\n<title>bowerbird-stubs rss</title>\n",
    );
    for item in items {
        let _ = write!(
            body,
            "<entry>\n<title>{name}</title>\n<link href=\"{link}\" />\n<id>{id}</id>\n\
             <updated>{date}</updated>\n<summary>{description}</summary>\n</entry>\n",
            name = escape(&item.release.name),
            link = escape(&item.link),
            id = item.id,
            date = published(item.release),
            description = escape(&rss_description(item.release)),
        );
    }
    body.push_str("</feed>\n");
    body
}

/// `?passkey=&q=&cat=movies|tv&page=`: a bare array; a torrent's link is built from its id.
async fn rss_search(
    State(sites): State<Arc<Sites>>,
    Path(path): Path<HashMap<String, String>>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let ask = match Ask::new(&path, &headers).await {
        Ok(ask) => ask,
        Err(answer) => return answer,
    };
    if !ask.takes(query.get("passkey").map(String::as_str), SITE_PASSKEY) {
        return rss_refused();
    }
    let offset = page_offset(query.get("page"), RSS_SEARCH_PAGE);
    let params = search_params(
        query.get("q").cloned().unwrap_or_default(),
        [
            ("imdbid", query.get("imdb").cloned()),
            ("tmdbid", None),
            ("tvdbid", None),
        ],
    );
    // An empty search browses the newest, as the site's front page does.
    let found = if is_feed(&params) {
        sites.feed(&ask, offset, RSS_SEARCH_PAGE)
    } else {
        let mode = match query.get("cat").map(String::as_str) {
            Some("movies") => "movie",
            Some("tv") => "tvsearch",
            _ => "search",
        };
        sites.search(&ask, mode, &params, offset, RSS_SEARCH_PAGE)
    };
    let torrents: Vec<Value> = (found.releases.iter())
        .map(|release| {
            let (id, _) = sites.list(release);
            json!({
                "id": id,
                "name": release.name,
                "category": category(release),
                "size": release.bytes,
                "seeders": release.seeders,
                "leechers": leechers(release),
                // The site's own clock, UTC with no zone said.
                "added": published(release).strftime("%Y-%m-%d %H:%M:%S").to_string(),
                "imdb": release.ids.imdb,
            })
        })
        .collect();
    if ask.is(SiteFault::Reshaped) {
        return axum::Json(json!({"results": torrents})).into_response();
    }
    axum::Json(Value::Array(torrents)).into_response()
}

async fn rss_download(
    State(sites): State<Arc<Sites>>,
    Path(path): Path<HashMap<String, String>>,
    headers: HeaderMap,
) -> Response {
    let ask = match Ask::new(&path, &headers).await {
        Ok(ask) => ask,
        Err(answer) => return answer,
    };
    let passkey = path.get("passkey").map(String::as_str);
    if !ask.takes(passkey, SITE_PASSKEY) {
        return rss_refused();
    }
    sites.download(&ask, path.get("id").map_or("", String::as_str), passkey)
}

// Public JSON: no sign-in, magnets.

/// What a public site behind a wall answers: an HTML page, 403.
fn public_refused() -> Response {
    (
        StatusCode::FORBIDDEN,
        [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
        "<!DOCTYPE html>\n<html><head><title>Access denied</title></head>\n\
         <body><h1>Access denied</h1><p>Sign in to continue.</p></body></html>\n",
    )
        .into_response()
}

/// `?query=&imdb=&tmdb=&tvdb=&season=&episode=&type=movie|tv&page=&limit=`; no query or
/// id is the Feed, newest first.
async fn public_torrents(
    State(sites): State<Arc<Sites>>,
    Path(path): Path<HashMap<String, String>>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let ask = match Ask::new(&path, &headers).await {
        Ok(ask) => ask,
        Err(answer) => return answer,
    };
    if ask.is(SiteFault::SignedOut) {
        return public_refused();
    }
    let limit = (query.get("limit").and_then(|l| l.parse().ok()))
        .unwrap_or(PUBLIC_PAGE)
        .clamp(1, PUBLIC_MAX);
    let offset = page_offset(query.get("page"), limit);
    let mut params = search_params(
        query.get("query").cloned().unwrap_or_default(),
        [
            ("imdbid", query.get("imdb").cloned()),
            ("tmdbid", query.get("tmdb").cloned()),
            ("tvdbid", query.get("tvdb").cloned()),
        ],
    );
    let found = if is_feed(&params) {
        sites.feed(&ask, offset, limit)
    } else {
        for (from, to) in [("season", "season"), ("episode", "ep")] {
            if let Some(value) = query.get(from) {
                params.insert(to.to_owned(), value.clone());
            }
        }
        let mode = match query.get("type").map(String::as_str) {
            Some("movie") => "movie",
            Some("tv") => "tvsearch",
            _ => "search",
        };
        sites.search(&ask, mode, &params, offset, limit)
    };
    let reshaped = ask.is(SiteFault::Reshaped);
    let torrents: Vec<Value> = (found.releases.iter().enumerate())
        .map(|(at, release)| {
            let (id, magnet) = sites.list(release);
            let mut torrent = json!({
                "id": id,
                "title": release.name,
                "type": if category(release) == "Movies" { "movie" } else { "tv" },
                "seeds": release.seeders,
                "peers": release.seeders + leechers(release),
                "uploaded_unix": published(release).as_second(),
                "imdb_code": release.ids.imdb,
                "tmdb_id": release.ids.tmdb,
                "tvdb_id": release.ids.tvdb,
                "magnet": (!ask.is(SiteFault::Unlinked) || at % 4 == 0).then(|| magnet.link()),
                "torrent_url": format!("{}/sites/public/torrent/{id}", ask.base),
            });
            if let Some(torrent) = torrent.as_object_mut() {
                let gib = release.bytes as f64 / (1024.0 * 1024.0 * 1024.0);
                if reshaped {
                    torrent.insert("size".to_owned(), json!(format!("{gib:.2} GB")));
                } else {
                    torrent.insert("size_bytes".to_owned(), json!(release.bytes));
                }
            }
            torrent
        })
        .collect();
    let list = if reshaped { "items" } else { "torrents" };
    axum::Json(json!({
        "status": "ok",
        "data": {
            "count": found.total,
            "page": offset / limit + 1,
            "limit": limit,
            list: torrents,
        },
    }))
    .into_response()
}

async fn public_download(
    State(sites): State<Arc<Sites>>,
    Path(path): Path<HashMap<String, String>>,
    headers: HeaderMap,
) -> Response {
    let ask = match Ask::new(&path, &headers).await {
        Ok(ask) => ask,
        Err(answer) => return answer,
    };
    if ask.is(SiteFault::SignedOut) {
        return public_refused();
    }
    sites.download(&ask, path.get("id").map_or("", String::as_str), None)
}
