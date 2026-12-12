//! A Torznab Indexer at `/api`: caps, search, movie and tvsearch. Every catalogue Title
//! has the same handful of made-up Releases, so Profiles and Rules have choices to make.
//! `/busy/<seconds>/api` answers its first call 429 with that Retry-After, then as `/api`.
//! A search with no query is the Feed, which gains a Release every `feed_every`.
//! `/packs/api` finds nothing either, and its Feed is a season-pack sequence
//! (#325), once: see [`PACK_SEQUENCE`].
//! `/quiet/api` answers every search with nothing but has the same Feed, so a Want can
//! only be found through it. `/few/api` answers as `/api` with a hundredth of the seeders:
//! a second Indexer offering the same Releases, less well seeded. `/week/api` brings what
//! a tracker brings in a week (see [`TorznabStub::week_entry`]) and is down for an hour.
//! `/linked/api` and `/passkey/api` answer as `/api` with download links that carry the
//! search's `apikey`, in the query or the path, and redirect to the magnet; a PLUME
//! Release's link is gone (404). `/files/api` answers as `/linked/api` with links that answer
//! the torrent file, the key in its announce URL.
//! `/refused/<status>/api` answers every call with that status, a 401 with Prowlarr's
//! `<error code="100">` body.
//! `/sites/` and `/fault/` are the Stub sites over the same catalogue and Feed (`sites.rs`).

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::ops::Range;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use axum::Router;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use jiff::Timestamp;
use jiff::civil::Date;
use url::form_urlencoded;

use crate::catalogue::{Catalogue, Entry, Episode, Film, Season, Show, add_days, fold};
use crate::magnet::{Magnet, Pack};
use crate::not_found::not_found;
use crate::stubs::{now, today};
use crate::torrent_file::torrent_file;

const PAGE: usize = 100;
const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
const FILM_CATEGORY: u32 = 2000;
const TV_CATEGORY: u32 = 5000;

/// Name tag, size of a film in GiB, seeders. An episode is a tenth of the size.
const QUALITIES: &[(&str, f64, u32)] = &[
    ("720p.WEB-DL.DDP5.1.x264-NESTLE", 2.4, 310),
    ("1080p.WEB-DL.DDP5.1.H.264-TWIG", 5.6, 540),
    ("1080p.BluRay.x264-PLUME", 11.8, 220),
    (
        "2160p.UHD.BluRay.REMUX.HDR.HEVC.TrueHD.Atmos-BOWER",
        61.3,
        45,
    ),
    // Hardcoded subtitles, which `reject_hardcoded_subs` turns away.
    ("1080p.HC.WEBRip.x264-MOSS", 3.1, 900),
];
/// The out-today film's Releases ([`crate::catalogue::OUT_TODAY`]): minutes after its first
/// search, tag, GiB, seeders. In the order of the measured timings (#329): 1080p web, 2160p
/// web a few minutes later, a proper of it, a remux well after; 4.0, 9.0, 9.0 and 32.9 GB/h.
pub const OUT_TODAY_SEQUENCE: &[(u64, &str, f64, u32)] = &[
    (0, "1080p.WEB-DL.DDP5.1.H.264-TWIG", 7.5, 400),
    (2, "2160p.WEB-DL.DDP5.1.HDR.HEVC-GLOSS", 16.8, 250),
    (4, "PROPER.2160p.WEB-DL.DDP5.1.HDR.HEVC-GLOSS", 16.8, 120),
    (
        15,
        "2160p.UHD.BluRay.REMUX.HDR.HEVC.TrueHD.Atmos-BOWER",
        61.3,
        60,
    ),
];
const PACK_QUALITY: &str = "1080p.BluRay.x264-PLUME";
/// A misbehaving film's extra Releases: twins of BOWER and PLUME with more seeders, so
/// Decide takes one first under `any` and under `1080p`.
const MISBEHAVING_QUALITIES: &[(&str, f64, u32)] = &[
    ("2160p.UHD.BluRay.REMUX.HDR.HEVC.TrueHD.Atmos", 61.3, 2200),
    ("1080p.BluRay.x264", 11.8, 2200),
];
/// Group, tags, size of an episode in GiB, seeders: anime is named `[Group] Name - 28 (tags)`.
const ANIME_QUALITIES: &[(&str, &str, f64, u32)] = &[
    ("NESTLE", "1080p WEB-DL x264", 1.4, 300),
    ("PLUME", "1080p BluRay x264", 2.2, 120),
];
/// The same for a show's first alias, without ids, as a tracker that names a show by its
/// romaji title offers it: only the Title's aliases tie these to it. The most seeders, so
/// Decide takes it.
const ALIAS_QUALITY: (&str, &str, f64, u32) = ("KAZE", "1080p BluRay x264", 2.1, 3000);
const ANIME_CATEGORY: u32 = 5070;

const CAPS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<caps>
  <server title="bowerbird-stubs" />
  <limits default="100" max="100" />
  <searching>
    <search available="yes" supportedParams="q" />
    <tv-search available="yes" supportedParams="q,season,ep,imdbid,tvdbid,tmdbid" />
    <movie-search available="yes" supportedParams="q,imdbid,tmdbid" />
  </searching>
  <categories>
    <category id="2000" name="Movies" />
    <category id="5000" name="TV" />
  </categories>
</caps>
"#;

static SEASON_EPISODE: LazyLock<regex::Regex> = LazyLock::new(|| {
    #[allow(clippy::expect_used, reason = "a constant pattern")]
    regex::Regex::new(r"(?i)\bS(\d{1,3})(?:E(\d{1,4}))?\b").expect("valid regex")
});

/// The group a Feed Release has; a later round through the catalogue adds its number, so
/// each is a new Release.
const FEED_GROUP: &str = "FEED";
const FEED_QUALITY: (&str, f64, u32) = ("1080p.BluRay.x264", 11.8, 150);

/// Where the Feed's clock stands, and the out-today film's: real time, or held so a test
/// reads pages from a Feed that does not move. A hold overrides the Playground clock.
#[derive(Debug, Clone, Default)]
pub(crate) struct FeedClock(Arc<Mutex<Option<Held>>>);

#[derive(Debug, Clone, Copy)]
enum Held {
    /// This long after the stub started.
    Since(Duration),
    /// At this moment: to keep step with a Bowerbird on a Playground clock.
    At(Timestamp),
}

impl FeedClock {
    pub(crate) fn hold(&self, since_start: Duration) {
        self.set(Held::Since(since_start));
    }

    pub(crate) fn hold_at(&self, at: Timestamp) {
        self.set(Held::At(at));
    }

    fn set(&self, hold: Held) {
        if let Ok(mut held) = self.0.lock() {
            *held = Some(hold);
        }
    }

    fn now(&self, started: Timestamp) -> Timestamp {
        match self.0.lock().ok().and_then(|held| *held) {
            Some(Held::Since(since_start)) => started + since_start,
            Some(Held::At(at)) => at,
            None => now(),
        }
    }
}

pub(crate) fn router(
    catalogue: Arc<Catalogue>,
    feed_every: Duration,
    clock: FeedClock,
    sessions: crate::sign_in_sites::SiteSessions,
) -> Router {
    let stub = Arc::new(TorznabStub {
        catalogue,
        started: now(),
        feed_every: feed_every.max(Duration::from_millis(1)),
        clock,
        keys: Mutex::default(),
        first_asked: Mutex::default(),
    });
    let busy = Router::new()
        .route("/busy/{seconds}/api", get(busy))
        .with_state(Arc::new(Busy {
            stub: Arc::clone(&stub),
            answered: Mutex::default(),
        }));
    Router::new()
        .route("/api", get(api))
        .route("/quiet/api", get(quiet))
        .route("/packs/api", get(packs))
        .route("/few/api", get(few))
        .route("/week/api", get(week))
        .route("/linked/api", get(linked))
        .route("/linked/dl", get(linked_download))
        .route("/passkey/api", get(passkey))
        .route("/passkey/dl/{key}/{file}", get(passkey_download))
        .route("/files/api", get(files))
        .route("/files/dl", get(files_download))
        .route("/refused/{status}/api", get(refused))
        .fallback(not_found)
        .with_state(Arc::clone(&stub))
        .merge(busy)
        .merge(crate::sites::router(stub, sessions))
}

struct Busy {
    stub: Arc<TorznabStub>,
    /// The `seconds` already answered 429.
    answered: Mutex<HashSet<u64>>,
}

async fn busy(
    State(busy): State<Arc<Busy>>,
    Path(seconds): Path<u64>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let first = busy
        .answered
        .lock()
        .map(|mut answered| answered.insert(seconds))
        .unwrap_or(false);
    if first {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            [(header::RETRY_AFTER, seconds.to_string())],
        )
            .into_response();
    }
    answer(&busy.stub, &params, Answer::Full, &Links::Magnet)
}

pub(crate) struct TorznabStub {
    catalogue: Arc<Catalogue>,
    started: Timestamp,
    feed_every: Duration,
    clock: FeedClock,
    /// Every `apikey` a search sent: the only keys `/linked/` and `/passkey/` links take.
    keys: Mutex<HashSet<String>>,
    /// When each out-today film was first searched for, by TMDB id: its Releases are
    /// published from then on.
    first_asked: Mutex<HashMap<u64, Timestamp>>,
}

impl TorznabStub {
    /// Keeps the out-today Releases published by `now`, each dated when it was, and starts
    /// a film's sequence at `now` if this is its first search.
    fn published_by(&self, now: Timestamp, releases: Vec<StubRelease>) -> Vec<StubRelease> {
        let Ok(mut first_asked) = self.first_asked.lock() else {
            return releases;
        };
        releases
            .into_iter()
            .filter_map(|mut release| {
                let Some(after) = release.after_first_asked else {
                    return Some(release);
                };
                let tmdb = release.ids.tmdb.unwrap_or_default();
                let at = *first_asked.entry(tmdb).or_insert(now) + after;
                release.published_at = Some(at);
                (at <= now).then_some(release)
            })
            .collect()
    }

    /// Every out-today Release published by `now`, newest first; none before a search.
    fn out_today_feed(&self, now: Timestamp) -> Vec<StubRelease> {
        let asked: Vec<u64> = match self.first_asked.lock() {
            Ok(first_asked) => first_asked.keys().copied().collect(),
            Err(_) => return Vec::new(),
        };
        let releases = (self.catalogue.films.iter())
            .filter(|film| asked.contains(&film.tmdb_id))
            .flat_map(film_releases)
            .collect();
        let mut published = self.published_by(now, releases);
        published.sort_by_key(|release| std::cmp::Reverse(release.published_at));
        published
    }

    /// The Feed newest first from `offset`: one Release per Feed entry, the first at start
    /// and one more every `feed_every`, cycling through the catalogue.
    fn feed(&self, now: Timestamp, offset: usize, limit: usize) -> Vec<StubRelease> {
        let entries = feed_entries(&self.catalogue);
        self.published(now, offset, limit, |k, _| cycled(&entries, k))
    }

    /// [`PACK_SEQUENCE`] newest first: entry 0 is nothing, so a Feed read before a Want
    /// exists marks nothing seen.
    fn packs_feed(&self, now: Timestamp, offset: usize, limit: usize) -> Vec<StubRelease> {
        let Some(show) = self.catalogue.show(PACK_SHOW) else {
            return Vec::new();
        };
        let Some(season) = show.season(PACK_SEASON) else {
            return Vec::new();
        };
        self.published(now, offset, limit, |k, _| {
            let release = match PACK_SEQUENCE.get(k.checked_sub(1)?)? {
                Some(number) => {
                    let episode = season.episodes.iter().find(|e| e.number == *number)?;
                    let mut release = episode_releases(show, episode).into_iter().nth(2)?;
                    release.seeders = 50;
                    release
                }
                None => pack(show, season),
            };
            Some(release)
        })
    }

    /// What searches take as today: the catalogue's, unless a Playground clock moves it.
    fn today(&self) -> Date {
        match bowerbird_core::date::playground_clock() {
            Some(_) => today(),
            None => self.catalogue.today,
        }
    }

    /// As [`TorznabStub::feed`], with a week's news between the usual entries.
    fn week_feed(&self, now: Timestamp, offset: usize, limit: usize) -> Vec<StubRelease> {
        let entries = feed_entries(&self.catalogue);
        self.published(now, offset, limit, |k, at| {
            // Only the fourth slot falls back, so a page never lists one Release twice.
            match k % 4 {
                3 => cycled(&entries, k / 4),
                _ => self.week_entry(k, at),
            }
        })
    }

    /// Of every four Feed entries: a film's Release no better than the one it has (a
    /// different group at the same quality), a better one (a PROPER, or 2160p), the latest
    /// episode out by `at` of a show still airing, and an entry of the usual Feed.
    fn week_entry(&self, k: usize, at: Timestamp) -> Option<StubRelease> {
        let n = k / 4;
        let films: Vec<&Film> = (self.catalogue.films.iter())
            .filter(|film| !film.out_today)
            .collect();
        let film = (!films.is_empty()).then(|| films[n % films.len()])?;
        let round = n / films.len();
        let base = format!("{}.{}", dotted(film.title), film.year());
        let (tag, gib, seeders) = match (k % 4, n % 2) {
            (0, _) => (format!("1080p.BluRay.x264-SPRIG{round}"), 11.8, 220),
            (1, 0) => (format!("1080p.BluRay.x264.PROPER-PLUME{round}"), 11.9, 260),
            (1, _) => (
                format!("2160p.WEB-DL.DDP5.1.HDR.HEVC-GLOSS{round}"),
                18.2,
                180,
            ),
            (2, _) => return self.aired(n, at),
            _ => return None,
        };
        let mut release = film_releases(film).into_iter().last()?;
        release.name = format!("{base}.{tag}");
        release.bytes = (gib * GIB) as u64;
        release.seeders = seeders;
        Some(release)
    }

    /// The latest episode out by `at` of the `n`th show still airing, as its search lists it.
    fn aired(&self, n: usize, at: Timestamp) -> Option<StubRelease> {
        let airing: Vec<&Show> = (self.catalogue.shows.iter())
            .filter(|show| show.airing && !show.anime)
            .collect();
        let show = (!airing.is_empty()).then(|| airing[n % airing.len()])?;
        let day = add_days(
            Date::constant(1970, 1, 1),
            at.as_second().div_euclid(86_400),
        );
        let episode = (show.seasons.iter())
            .flat_map(|season| &season.episodes)
            .rfind(|episode| episode.air <= day)?;
        episode_releases(show, episode).into_iter().nth(1)
    }

    /// How many entries of the usual Feed are published by `now`.
    fn published_count(&self, now: Timestamp) -> usize {
        let elapsed = now.duration_since(self.started).unsigned_abs();
        let every = self.feed_every.as_nanos().max(1);
        usize::try_from(elapsed.as_nanos() / every)
            .unwrap_or(usize::MAX)
            .saturating_add(1)
    }

    /// The Feed `/api` reads, from `offset`: the usual Feed and the out-today Releases
    /// merged newest first.
    pub(crate) fn feed_page(&self, offset: usize, limit: usize) -> Vec<StubRelease> {
        let at = self.clock.now(self.started);
        let usual = self.feed(at, 0, offset.saturating_add(limit));
        let mut merged = self.out_today_feed(at);
        merged.extend(usual);
        merged.sort_by_key(|release| std::cmp::Reverse(release.published_at));
        merged.into_iter().skip(offset).take(limit).collect()
    }

    /// How many Releases [`TorznabStub::feed_page`] holds now, every page together.
    pub(crate) fn feed_total(&self) -> usize {
        let at = self.clock.now(self.started);
        self.published_count(at) + self.out_today_feed(at).len()
    }

    /// What a search finds, the out-today Releases dated as they appear.
    pub(crate) fn found(&self, mode: &str, params: &HashMap<String, String>) -> Vec<StubRelease> {
        let found = search(&self.catalogue, self.today(), mode, params);
        self.published_by(self.clock.now(self.started), found)
    }

    /// Entries `0..` published one every `feed_every` from the start, newest first.
    fn published(
        &self,
        now: Timestamp,
        offset: usize,
        limit: usize,
        entry: impl Fn(usize, Timestamp) -> Option<StubRelease>,
    ) -> Vec<StubRelease> {
        let published = self.published_count(now);
        let mut page = Vec::new();
        for k in (0..published).rev().skip(offset).take(limit) {
            // From the start, not back from now: a date that moved with each read would put
            // a Release published between two reads behind the Cursor, never to be read.
            let at = self.started + self.feed_every * u32::try_from(k).unwrap_or(u32::MAX);
            let Some(mut release) = entry(k, at) else {
                continue;
            };
            release.published_at = Some(at);
            page.push(release);
        }
        page
    }
}

/// The `k`th of `entries` round and round, renamed each round so it is a new Release.
fn cycled(entries: &[StubRelease], k: usize) -> Option<StubRelease> {
    let mut release = entries.get(k % entries.len().max(1))?.clone();
    let round = k / entries.len();
    if round > 0 {
        release.name = format!("{}{round}", release.name);
    }
    Some(release)
}

/// Every film, then each show's latest aired episode, at one quality.
pub(crate) fn feed_entries(catalogue: &Catalogue) -> Vec<StubRelease> {
    let (tag, gib, seeders) = FEED_QUALITY;
    // Each search lists a film's Releases with its pack and ids; the Feed's shares them.
    let films = catalogue
        .films
        .iter()
        .filter(|film| !film.out_today)
        .flat_map(|film| film_releases(film).into_iter().next().map(|r| (film, r)));
    let mut entries: Vec<StubRelease> = Vec::new();
    for (film, mut release) in films {
        release.name = format!("{}.{}.{tag}-{FEED_GROUP}", dotted(film.title), film.year());
        release.bytes = (gib * GIB) as u64;
        release.seeders = seeders;
        entries.push(release);
    }
    for show in catalogue.shows.iter().filter(|show| !show.anime) {
        let aired = show
            .seasons
            .iter()
            .flat_map(|season| &season.episodes)
            .rfind(|episode| episode.air <= catalogue.today);
        let Some(episode) = aired else {
            continue;
        };
        if let Some(mut release) = episode_releases(show, episode).into_iter().next() {
            release.name = format!(
                "{}.S{:02}E{:02}.{tag}-{FEED_GROUP}",
                dotted(show.name),
                episode.season,
                episode.number
            );
            release.bytes = (gib * GIB / 10.0) as u64;
            entries.push(release);
        }
    }
    entries
}

/// One made-up offering, before it becomes an `<item>`.
#[derive(Debug, Clone)]
pub struct StubRelease {
    pub name: String,
    pub bytes: u64,
    pub seeders: u32,
    pub category: u32,
    pub published: Date,
    /// To the second, for the Feed; `published` at noon otherwise.
    pub published_at: Option<Timestamp>,
    /// An out-today Release: published this long after its film's first search.
    pub after_first_asked: Option<Duration>,
    pub ids: Ids,
    /// One per episode for a season pack; empty for a single video.
    pub files: Vec<String>,
    pub pack: Pack,
}

#[derive(Debug, Clone, Default)]
pub struct Ids {
    pub imdb: Option<&'static str>,
    pub tmdb: Option<u64>,
    pub tvdb: Option<u64>,
}

async fn api(
    State(stub): State<Arc<TorznabStub>>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    answer(&stub, &params, Answer::Full, &Links::Magnet)
}

/// A wrong key, as Prowlarr answers it on a 401; any other status bare.
async fn refused(Path(status): Path<u16>) -> Response {
    let status = StatusCode::from_u16(status).unwrap_or(StatusCode::FORBIDDEN);
    if status == StatusCode::UNAUTHORIZED {
        let body = r#"<?xml version="1.0" encoding="UTF-8"?><error code="100" description="Invalid API Key"/>"#;
        return (status, xml(body.to_owned())).into_response();
    }
    status.into_response()
}

async fn quiet(
    State(stub): State<Arc<TorznabStub>>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    answer(&stub, &params, Answer::Quiet, &Links::Magnet)
}

async fn packs(
    State(stub): State<Arc<TorznabStub>>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    answer(&stub, &params, Answer::Packs, &Links::Magnet)
}

/// Game of Thrones season 8, six episodes, in the order `/packs/api`'s Feed brings them:
/// an episode by number, `None` for the season pack. The project's example, one episode
/// longer: the pack comes with only the last episode missing.
pub const PACK_SEQUENCE: &[Option<u32>] =
    &[Some(1), Some(2), Some(4), Some(3), Some(5), None, Some(6)];
const PACK_SHOW: u64 = 1399;
const PACK_SEASON: u32 = 8;

async fn few(
    State(stub): State<Arc<TorznabStub>>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    answer(&stub, &params, Answer::FewSeeders, &Links::Magnet)
}

async fn week(
    State(stub): State<Arc<TorznabStub>>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let since = bowerbird_core::date::playground_clock().map(|clock| clock.since);
    if since.is_some_and(|since| WEEK_DOWN.contains(&(now().as_second() - since))) {
        return (StatusCode::SERVICE_UNAVAILABLE, "down for the hour").into_response();
    }
    answer(&stub, &params, Answer::Week, &Links::Magnet)
}

async fn linked(
    State(stub): State<Arc<TorznabStub>>,
    headers: HeaderMap,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let links = stub.download_links(&headers, &params, KeyIn::Query);
    answer(&stub, &params, Answer::Full, &links)
}

async fn passkey(
    State(stub): State<Arc<TorznabStub>>,
    headers: HeaderMap,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let links = stub.download_links(&headers, &params, KeyIn::Path);
    answer(&stub, &params, Answer::Full, &links)
}

async fn linked_download(
    State(stub): State<Arc<TorznabStub>>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    stub.download(params.get("apikey"), params.get("magnet"), None)
}

async fn passkey_download(
    State(stub): State<Arc<TorznabStub>>,
    headers: HeaderMap,
    Path((key, _file)): Path<(String, String)>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let tracker = format!("http://{}/announce/{key}", host(&headers));
    stub.download(Some(&key), params.get("magnet"), Some(&tracker))
}

async fn files(
    State(stub): State<Arc<TorznabStub>>,
    headers: HeaderMap,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let links = stub.download_links(&headers, &params, KeyIn::File);
    answer(&stub, &params, Answer::Full, &links)
}

/// The torrent file, its announce URL holding the key as a private tracker's does.
async fn files_download(
    State(stub): State<Arc<TorznabStub>>,
    headers: HeaderMap,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let key = params.get("apikey");
    match stub.linked_torrent(key, params.get("magnet")) {
        Ok(magnet) => {
            let announce = format!(
                "http://{}/announce/{}",
                host(&headers),
                key.map_or("", String::as_str)
            );
            let file = torrent_file(&magnet, Some(&announce));
            ([(header::CONTENT_TYPE, "application/x-bittorrent")], file).into_response()
        }
        Err(answer) => answer,
    }
}

/// The group whose links `/linked/`, `/passkey/` and `/files/` answer 404, as a removed torrent's:
/// the Release Decide takes first under the `1080p` Profile.
const GONE_GROUP: &str = "-PLUME";

impl TorznabStub {
    /// Remembers the search's key, which every link carries back.
    fn download_links(
        &self,
        headers: &HeaderMap,
        params: &HashMap<String, String>,
        key_in: KeyIn,
    ) -> Links {
        let key = params.get("apikey").cloned().unwrap_or_default();
        if let Ok(mut keys) = self.keys.lock() {
            keys.insert(key.clone());
        }
        Links::Download {
            base: format!("http://{}", host(headers)),
            key,
            key_in,
        }
    }

    /// The link's torrent; `Err` is the answer to a key no search sent (401) or a torrent
    /// that is gone (404).
    fn linked_torrent(
        &self,
        key: Option<&String>,
        magnet: Option<&String>,
    ) -> Result<Magnet, Response> {
        let known = self
            .keys
            .lock()
            .is_ok_and(|keys| key.is_some_and(|key| !key.is_empty() && keys.contains(key)));
        if !known {
            return Err((StatusCode::UNAUTHORIZED, "unknown key").into_response());
        }
        let Some(magnet) = magnet.and_then(|magnet| Magnet::parse(magnet)) else {
            return Err((StatusCode::NOT_FOUND, "no such torrent").into_response());
        };
        if magnet.name.ends_with(GONE_GROUP) {
            return Err((StatusCode::NOT_FOUND, "torrent removed").into_response());
        }
        Ok(magnet)
    }

    /// A redirect to the magnet, as Prowlarr answers, with a tracker whose address holds
    /// the passkey when there is one.
    fn download(
        &self,
        key: Option<&String>,
        magnet: Option<&String>,
        tracker: Option<&str>,
    ) -> Response {
        let magnet = match self.linked_torrent(key, magnet) {
            Ok(magnet) => magnet,
            Err(answer) => return answer,
        };
        let mut location = magnet.link();
        if let Some(tracker) = tracker {
            let tracker: String = form_urlencoded::byte_serialize(tracker.as_bytes()).collect();
            location = format!("{location}&tr={tracker}");
        }
        (StatusCode::FOUND, [(header::LOCATION, location)]).into_response()
    }
}

pub(crate) fn host(headers: &HeaderMap) -> &str {
    headers
        .get(header::HOST)
        .and_then(|host| host.to_str().ok())
        .unwrap_or("127.0.0.1")
}

/// What an item's link is: the magnet, or a download link that carries the search's key.
enum Links {
    Magnet,
    Download {
        base: String,
        key: String,
        key_in: KeyIn,
    },
}

#[derive(Clone, Copy)]
enum KeyIn {
    /// `/linked/dl?apikey=<key>`, as Prowlarr's links are.
    Query,
    /// `/passkey/dl/<key>/<hash>.torrent`, as a private tracker's RSS links are.
    Path,
    /// `/files/dl?apikey=<key>`, answering with the torrent file.
    File,
}

impl Links {
    fn link(&self, magnet: &Magnet) -> String {
        let Self::Download { base, key, key_in } = self else {
            return magnet.link();
        };
        let encoded: String = form_urlencoded::byte_serialize(magnet.link().as_bytes()).collect();
        match key_in {
            KeyIn::Query => format!("{base}/linked/dl?apikey={key}&magnet={encoded}"),
            KeyIn::File => format!("{base}/files/dl?apikey={key}&magnet={encoded}"),
            KeyIn::Path => format!(
                "{base}/passkey/dl/{key}/{hash}.torrent?magnet={encoded}",
                hash = magnet.hash
            ),
        }
    }
}

/// When `/week/api` is down, in seconds after the Playground clock's `since`: an hour on
/// the third day. It never is without a Playground clock.
const WEEK_DOWN: Range<i64> = 50 * 3600..51 * 3600;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Answer {
    Full,
    /// Searches find nothing.
    Quiet,
    /// A hundredth of the seeders.
    FewSeeders,
    /// The week's Feed.
    Week,
    /// Searches find nothing; the Feed is [`PACK_SEQUENCE`].
    Packs,
}

/// No query, no ids: what an Indexer's Feed is asked.
fn is_feed(mode: &str, params: &HashMap<String, String>) -> bool {
    let asked = |key: &str| {
        params
            .get(key)
            .is_some_and(|value| !value.trim().is_empty())
    };
    mode == "search" && !["q", "imdbid", "tmdbid", "tvdbid"].into_iter().any(asked)
}

fn answer(
    stub: &TorznabStub,
    params: &HashMap<String, String>,
    how: Answer,
    links: &Links,
) -> Response {
    let mode = params.get("t").map_or("search", String::as_str);
    if mode == "caps" {
        return xml(CAPS.to_owned());
    }
    if !matches!(mode, "search" | "movie" | "tvsearch") {
        // Torznab error 202: no such function.
        let body = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><error code="202" description="no such function: {}" />"#,
            escape(mode)
        );
        return (StatusCode::BAD_REQUEST, xml(body)).into_response();
    }
    let offset: usize = params
        .get("offset")
        .and_then(|o| o.parse().ok())
        .unwrap_or(0);
    let limit: usize = params
        .get("limit")
        .and_then(|l| l.parse().ok())
        .unwrap_or(PAGE)
        .min(PAGE);
    if is_feed(mode, params) {
        let at = stub.clock.now(stub.started);
        let page = match how {
            Answer::Week => stub.week_feed(at, offset, limit),
            Answer::Packs => stub.packs_feed(at, offset, limit),
            _ => stub.feed_page(offset, limit),
        };
        return xml(rss(&page.iter().collect::<Vec<_>>(), links));
    }
    let mut releases = if matches!(how, Answer::Quiet | Answer::Packs) {
        Vec::new()
    } else {
        stub.found(mode, params)
    };
    if how == Answer::FewSeeders {
        for release in &mut releases {
            release.seeders /= 100;
        }
    }
    let page: Vec<&StubRelease> = releases.iter().skip(offset).take(limit).collect();
    xml(rss(&page, links))
}

fn xml(body: String) -> Response {
    ([(header::CONTENT_TYPE, "application/rss+xml")], body).into_response()
}

/// Ids first, then the name in `q`. Parts unreleased by `today` have nothing.
pub fn search(
    catalogue: &Catalogue,
    today: Date,
    mode: &str,
    params: &HashMap<String, String>,
) -> Vec<StubRelease> {
    let param = |key: &str| {
        params
            .get(key)
            .map(String::as_str)
            .filter(|v| !v.is_empty())
    };
    let number =
        |key: &str| param(key).and_then(|v| v.trim_start_matches("tt").parse::<u64>().ok());
    let imdb = number("imdbid");
    let tmdb = number("tmdbid");
    let tvdb = number("tvdbid");
    let q = param("q").unwrap_or_default();
    let (films, shows) = match mode {
        "movie" => (true, false),
        "tvsearch" => (false, true),
        _ => {
            let categories = param("cat").unwrap_or_default();
            let wants = |category: u32| {
                categories.is_empty()
                    || categories
                        .split(',')
                        .filter_map(|c| c.trim().parse::<u32>().ok())
                        .any(|c| c / 1000 == category / 1000)
            };
            (wants(FILM_CATEGORY), wants(TV_CATEGORY))
        }
    };
    let imdb_number = |id: &str| id.trim_start_matches("tt").parse::<u64>().ok();
    let by_id = if films {
        catalogue
            .films
            .iter()
            .find(|f| Some(f.tmdb_id) == tmdb || (imdb.is_some() && imdb_number(f.imdb_id) == imdb))
            .map(Entry::Film)
    } else {
        None
    };
    let by_id = by_id.or_else(|| {
        shows
            .then(|| {
                catalogue.shows.iter().find(|s| {
                    Some(s.tvdb_id) == tvdb
                        || Some(s.tmdb_id) == tmdb
                        || (imdb.is_some() && imdb_number(s.imdb_id) == imdb)
                })
            })
            .flatten()
            .map(Entry::Show)
    });
    let asked_by_id = imdb.is_some() || tmdb.is_some() || tvdb.is_some();
    let entry = match by_id {
        Some(entry) => Some(entry),
        None if asked_by_id => None,
        None => catalogue.named_in(q).filter(|entry| match entry {
            Entry::Film(_) => films,
            Entry::Show(_) => shows,
        }),
    };
    // `S02E05` or `S02` in the text counts as season and ep when those are absent.
    let in_text = SEASON_EPISODE.captures(q);
    let from_text = |group: usize| {
        in_text
            .as_ref()
            .and_then(|c| c.get(group))
            .and_then(|m| m.as_str().parse::<u32>().ok())
    };
    let season = param("season")
        .and_then(|s| s.parse().ok())
        .or_else(|| from_text(1));
    let episode = param("ep")
        .and_then(|e| e.parse().ok())
        .or_else(|| from_text(2));
    match entry {
        Some(Entry::Film(film)) => film_releases(film),
        // Anime trackers number across seasons, so `season` and `ep` find nothing; the
        // number ends `q` instead, as in `Attack on Titan 28`.
        Some(Entry::Show(show)) if show.anime => match (season, episode) {
            (None, None) => {
                // The shape `SearchQuery.absolute` sends. No number returns every aired
                // episode, as an RSS-like query wants.
                let absolute = q
                    .split_whitespace()
                    .next_back()
                    .and_then(|n| n.parse().ok());
                anime_releases(show, today, absolute)
            }
            _ => Vec::new(),
        },
        Some(Entry::Show(show)) => show_releases(show, today, season, episode),
        None => Vec::new(),
    }
}

fn film_releases(film: &Film) -> Vec<StubRelease> {
    let base = format!("{}.{}", dotted(film.title), film.year());
    let pack = film.pack;
    let ids = || Ids {
        imdb: Some(film.imdb_id),
        tmdb: Some(film.tmdb_id),
        tvdb: None,
    };
    if film.out_today {
        return (OUT_TODAY_SEQUENCE.iter())
            .map(|&(minutes, tag, gib, seeders)| StubRelease {
                name: format!("{base}.{tag}"),
                bytes: (gib * GIB) as u64,
                seeders,
                category: FILM_CATEGORY,
                published: film.digital(),
                published_at: None,
                after_first_asked: Some(Duration::from_secs(minutes * 60)),
                ids: ids(),
                files: Vec::new(),
                pack,
            })
            .collect();
    }
    let misbehaving = film.misbehaving.into_iter().flat_map(|misbehaviour| {
        MISBEHAVING_QUALITIES
            .iter()
            .map(move |&(tag, gib, seeders)| {
                (format!("{tag}-{}", misbehaviour.group()), gib, seeders)
            })
    });
    let qualities = QUALITIES
        .iter()
        .map(|&(tag, gib, seeders)| (tag.to_owned(), gib, seeders));
    misbehaving
        .chain(qualities)
        .map(|(tag, gib, seeders)| StubRelease {
            name: format!("{base}.{tag}"),
            bytes: (gib * GIB) as u64,
            seeders,
            category: FILM_CATEGORY,
            published: film.digital(),
            published_at: None,
            after_first_asked: None,
            ids: ids(),
            files: Vec::new(),
            pack,
        })
        .collect()
}

fn show_releases(
    show: &Show,
    today: Date,
    season: Option<u32>,
    episode: Option<u32>,
) -> Vec<StubRelease> {
    let seasons = show
        .seasons
        .iter()
        .filter(|s| season.is_none_or(|number| s.number == number));
    let mut releases = Vec::new();
    for season in seasons {
        if season.complete(today) {
            releases.push(pack(show, season));
        }
        let episodes = season
            .episodes
            .iter()
            .filter(|e| e.air <= today)
            .filter(|e| episode.is_none_or(|number| e.number == number));
        for episode in episodes {
            releases.extend(episode_releases(show, episode));
        }
    }
    releases
}

/// One Release per quality for each aired episode, numbered across seasons, and one under
/// the show's alias; no packs.
fn anime_releases(show: &Show, today: Date, absolute: Option<u32>) -> Vec<StubRelease> {
    let episodes = show.seasons.iter().flat_map(|season| &season.episodes);
    let alias = show
        .aliases
        .first()
        .map(|alias| (*alias, ALIAS_QUALITY, Ids::default()));
    let named = ANIME_QUALITIES
        .iter()
        .map(|quality| (show.name, *quality, show_ids(show)));
    let offers: Vec<_> = alias.into_iter().chain(named).collect();
    let mut releases = Vec::new();
    for (number, episode) in (1..).zip(episodes) {
        if episode.air > today || absolute.is_some_and(|a| a != number) {
            continue;
        }
        for (name, (group, tags, gib, seeders), ids) in &offers {
            releases.push(StubRelease {
                name: format!("[{group}] {name} - {number:02} ({tags})"),
                bytes: (gib * GIB) as u64,
                seeders: *seeders,
                category: ANIME_CATEGORY,
                published: episode.air,
                published_at: None,
                after_first_asked: None,
                ids: ids.clone(),
                files: Vec::new(),
                pack: Pack::Loose,
            });
        }
    }
    releases
}

fn show_ids(show: &Show) -> Ids {
    Ids {
        imdb: Some(show.imdb_id),
        tmdb: Some(show.tmdb_id),
        tvdb: Some(show.tvdb_id),
    }
}

fn episode_releases(show: &Show, episode: &Episode) -> Vec<StubRelease> {
    let base = format!(
        "{}.S{:02}E{:02}",
        dotted(show.name),
        episode.season,
        episode.number
    );
    QUALITIES
        .iter()
        .map(|&(tag, gib, seeders)| StubRelease {
            name: format!("{base}.{tag}"),
            bytes: (gib * GIB / 10.0) as u64,
            seeders: seeders / 3,
            category: TV_CATEGORY,
            published: episode.air,
            published_at: None,
            after_first_asked: None,
            ids: show_ids(show),
            files: Vec::new(),
            pack: Pack::Loose,
        })
        .collect()
}

fn pack(show: &Show, season: &Season) -> StubRelease {
    let show_name = dotted(show.name);
    let files: Vec<String> = season
        .episodes
        .iter()
        .map(|e| {
            format!(
                "{show_name}.S{:02}E{:02}.{PACK_QUALITY}.mkv",
                e.season, e.number
            )
        })
        .collect();
    let episode_bytes = 11.8 * GIB / 10.0;
    StubRelease {
        name: format!("{show_name}.S{:02}.{PACK_QUALITY}", season.number),
        bytes: (episode_bytes * files.len() as f64) as u64,
        seeders: 120,
        category: TV_CATEGORY,
        published: season.episodes.last().map_or(show.first_air, |e| e.air),
        published_at: None,
        after_first_asked: None,
        ids: show_ids(show),
        files,
        pack: Pack::Loose,
    }
}

/// `Mad Max: Fury Road` → `Mad.Max.Fury.Road`, as scene names spell it.
fn dotted(title: &str) -> String {
    let mut out = String::with_capacity(title.len());
    for c in title.chars() {
        let c = fold(c);
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if c == '&' {
            out.push_str("and");
        } else if (c.is_whitespace() || matches!(c, '-' | '·' | '.')) && !out.ends_with('.') {
            out.push('.');
        }
    }
    out.trim_matches('.').to_owned()
}

fn rss(releases: &[&StubRelease], links: &Links) -> String {
    let mut body = String::from(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:torznab="http://torznab.com/schemas/2015/feed">
<channel>
<title>bowerbird-stubs</title>
"#,
    );
    for release in releases {
        let magnet = Magnet::new(
            &release.name,
            release.bytes,
            release.files.clone(),
            release.pack,
        );
        let link = escape(&links.link(&magnet));
        let date = match release.published_at {
            Some(at) => at.strftime("%a, %d %b %Y %H:%M:%S +0000").to_string(),
            None => release
                .published
                .strftime("%a, %d %b %Y 12:00:00 +0000")
                .to_string(),
        };
        let name = escape(&release.name);
        let _ = write!(
            body,
            r#"<item>
<title>{name}</title>
<guid>{hash}</guid>
<link>{link}</link>
<size>{bytes}</size>
<pubDate>{date}</pubDate>
<enclosure url="{link}" length="{bytes}" type="application/x-bittorrent" />
<torznab:attr name="category" value="{category}" />
<torznab:attr name="seeders" value="{seeders}" />
<torznab:attr name="peers" value="{peers}" />
<torznab:attr name="infohash" value="{hash}" />
<torznab:attr name="magneturl" value="{link}" />
"#,
            hash = magnet.hash,
            bytes = release.bytes,
            category = release.category,
            seeders = release.seeders,
            peers = release.seeders + release.seeders / 4,
        );
        if let Some(imdb) = release.ids.imdb {
            let _ = writeln!(body, r#"<torznab:attr name="imdbid" value="{imdb}" />"#);
        }
        if let Some(tmdb) = release.ids.tmdb {
            let _ = writeln!(body, r#"<torznab:attr name="tmdbid" value="{tmdb}" />"#);
        }
        if let Some(tvdb) = release.ids.tvdb {
            let _ = writeln!(body, r#"<torznab:attr name="tvdbid" value="{tvdb}" />"#);
        }
        body.push_str("</item>\n");
    }
    body.push_str("</channel>\n</rss>\n");
    body
}

pub(crate) fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalogue() -> Catalogue {
        Catalogue::new("2026-12-11".parse().unwrap())
    }

    fn names(mode: &str, params: &[(&str, &str)]) -> Vec<String> {
        let params = params
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        let catalogue = catalogue();
        search(&catalogue, catalogue.today, mode, &params)
            .into_iter()
            .map(|release| release.name)
            .collect()
    }

    #[test]
    fn a_film_by_id_or_name_has_one_release_per_quality() {
        let by_id = names("movie", &[("imdbid", "1160419")]);
        assert_eq!(by_id.len(), QUALITIES.len());
        assert_eq!(by_id[2], "Dune.2021.1080p.BluRay.x264-PLUME");
        assert_eq!(names("movie", &[("q", "Dune 2021")]), by_id);
        assert_eq!(
            names("movie", &[("q", "Mad Max Fury Road")])[0],
            "Mad.Max.Fury.Road.2015.720p.WEB-DL.DDP5.1.x264-NESTLE"
        );
        assert!(
            names("movie", &[("imdbid", "9999999")]).is_empty(),
            "unknown id"
        );
        assert!(names("tvsearch", &[("q", "Dune")]).is_empty(), "not a show");
    }

    #[test]
    fn a_misbehaving_film_lists_its_bad_release_first() {
        let gladiator = names("movie", &[("q", "Gladiator 2000")]);
        assert_eq!(
            gladiator.len(),
            QUALITIES.len() + MISBEHAVING_QUALITIES.len()
        );
        assert_eq!(
            gladiator[0],
            "Gladiator.2000.2160p.UHD.BluRay.REMUX.HDR.HEVC.TrueHD.Atmos-STALL"
        );
        assert_eq!(gladiator[1], "Gladiator.2000.1080p.BluRay.x264-STALL");
        assert_eq!(gladiator[4], "Gladiator.2000.1080p.BluRay.x264-PLUME");
        let inception = names("movie", &[("q", "Inception")]);
        assert_eq!(inception[1], "Inception.2010.1080p.BluRay.x264-ERROR");
    }

    #[test]
    fn an_episode_has_its_releases_and_its_season_pack() {
        let found = names(
            "tvsearch",
            &[("tvdbid", "81189"), ("season", "1"), ("ep", "3")],
        );
        assert_eq!(found[0], "Breaking.Bad.S01.1080p.BluRay.x264-PLUME");
        assert_eq!(
            found[1],
            "Breaking.Bad.S01E03.720p.WEB-DL.DDP5.1.x264-NESTLE"
        );
        assert_eq!(found.len(), 1 + QUALITIES.len());
        assert_eq!(names("tvsearch", &[("q", "Breaking Bad S01E03")]), found);
    }

    #[test]
    fn anime_is_numbered_across_seasons() {
        let found = names("tvsearch", &[("q", "Attack on Titan 28")]);
        assert_eq!(
            found,
            [
                "[KAZE] Shingeki no Kyojin - 28 (1080p BluRay x264)",
                "[NESTLE] Attack on Titan - 28 (1080p WEB-DL x264)",
                "[PLUME] Attack on Titan - 28 (1080p BluRay x264)",
            ]
        );
        assert_eq!(names("tvsearch", &[("q", "Shingeki no Kyojin 28")]), found);
        let by_season = [("tvdbid", "267440"), ("season", "2"), ("ep", "3")];
        assert!(names("tvsearch", &by_season).is_empty());
    }

    #[test]
    fn unreleased_episodes_have_nothing_and_their_season_no_pack() {
        let out = names(
            "tvsearch",
            &[("tvdbid", "371980"), ("season", "3"), ("ep", "2")],
        );
        assert_eq!(out.len(), QUALITIES.len(), "aired, and no pack: {out:?}");
        let unreleased = names(
            "tvsearch",
            &[("tvdbid", "371980"), ("season", "3"), ("ep", "7")],
        );
        assert!(unreleased.is_empty(), "{unreleased:?}");
    }

    #[test]
    fn the_feed_gains_a_release_every_interval_and_comes_round_renamed() {
        let stub = TorznabStub {
            catalogue: Arc::new(catalogue()),
            started: Timestamp::from_second(1_000_000).unwrap(),
            feed_every: Duration::from_secs(20),
            clock: FeedClock::default(),
            keys: Mutex::default(),
            first_asked: Mutex::default(),
        };
        let at = |seconds: i64| Timestamp::from_second(1_000_000 + seconds).unwrap();
        let names = |page: Vec<StubRelease>| -> Vec<String> {
            page.into_iter().map(|release| release.name).collect()
        };
        assert_eq!(
            names(stub.feed(at(45), 0, 100)),
            [
                "Arrival.2016.1080p.BluRay.x264-FEED",
                "Amelie.2001.1080p.BluRay.x264-FEED",
                "Alien.1979.1080p.BluRay.x264-FEED",
            ],
            "newest first"
        );
        assert_eq!(
            names(stub.feed(at(45), 1, 1)),
            ["Amelie.2001.1080p.BluRay.x264-FEED"]
        );
        let entries = feed_entries(&stub.catalogue).len();
        let round = i64::try_from(entries).unwrap() * 20;
        assert_eq!(
            names(stub.feed(at(round), 0, 1)),
            ["Alien.1979.1080p.BluRay.x264-FEED1"],
            "a new Release each round"
        );
        let params = HashMap::from([("cat".to_owned(), "2000,5000".to_owned())]);
        assert!(is_feed("search", &params));
        let params = HashMap::from([("q".to_owned(), "Dune".to_owned())]);
        assert!(!is_feed("search", &params));
    }

    #[test]
    fn the_week_feed_brings_a_twin_a_better_one_an_episode_just_out_and_the_usual() {
        let stub = TorznabStub {
            catalogue: Arc::new(catalogue()),
            started: Timestamp::from_second(1_000_000).unwrap(),
            feed_every: Duration::from_secs(600),
            clock: FeedClock::default(),
            keys: Mutex::default(),
            first_asked: Mutex::default(),
        };
        let today = bowerbird_core::date::days(&stub.catalogue.today.to_string()).unwrap();
        let start = Timestamp::from_second(today * 86_400).unwrap();
        let in_a_week = Timestamp::from_second((today + 7) * 86_400).unwrap();
        let names: Vec<String> = (0..8)
            .map(|k| stub.week_entry(k, start).map(|release| release.name))
            .map(|name| name.unwrap_or_default())
            .collect();
        assert_eq!(names[0], "Alien.1979.1080p.BluRay.x264-SPRIG0");
        assert_eq!(names[1], "Alien.1979.1080p.BluRay.x264.PROPER-PLUME0");
        assert!(
            names[2].contains(".S0") && names[2].ends_with("-TWIG"),
            "{names:?}"
        );
        assert_eq!(names[3], "", "the usual Feed's entry");
        assert_eq!(names[5], "Amelie.2001.2160p.WEB-DL.DDP5.1.HDR.HEVC-GLOSS0");
        assert_ne!(
            stub.week_entry(2, in_a_week).map(|release| release.name),
            Some(names[2].clone()),
            "a week on, a later episode is out"
        );
    }

    #[test]
    fn the_out_today_film_publishes_its_releases_from_its_first_search() {
        let stub = TorznabStub {
            catalogue: Arc::new(catalogue()),
            started: Timestamp::from_second(1_000_000).unwrap(),
            feed_every: Duration::from_secs(3600),
            clock: FeedClock::default(),
            keys: Mutex::default(),
            first_asked: Mutex::default(),
        };
        let at = |minutes: i64| Timestamp::from_second(1_000_000 + minutes * 60).unwrap();
        let out_today = |feed: &[StubRelease]| -> Vec<String> {
            (feed.iter())
                .filter(|release| release.after_first_asked.is_some())
                .map(|release| release.name.clone())
                .collect()
        };
        assert!(
            out_today(&stub.out_today_feed(at(60))).is_empty(),
            "never searched"
        );
        let params = HashMap::from([("q".to_owned(), "Kestrel Point".to_owned())]);
        let today = stub.catalogue.today;
        let search = |now| stub.published_by(now, search(&stub.catalogue, today, "movie", &params));
        let first = search(at(10));
        assert_eq!(out_today(&first).len(), 1);
        assert_eq!(first[0].published_at, Some(at(10)));
        let later = search(at(16));
        assert_eq!(out_today(&later).len(), 3, "{later:?}");
        assert_eq!(
            later[2].published_at,
            Some(at(14)),
            "dated when it appeared"
        );
        assert_eq!(
            out_today(&stub.out_today_feed(at(30))),
            [
                "Kestrel.Point.2026.2160p.UHD.BluRay.REMUX.HDR.HEVC.TrueHD.Atmos-BOWER",
                "Kestrel.Point.2026.PROPER.2160p.WEB-DL.DDP5.1.HDR.HEVC-GLOSS",
                "Kestrel.Point.2026.2160p.WEB-DL.DDP5.1.HDR.HEVC-GLOSS",
                "Kestrel.Point.2026.1080p.WEB-DL.DDP5.1.H.264-TWIG",
            ],
            "newest first"
        );
        assert!(
            !feed_entries(&stub.catalogue)
                .iter()
                .any(|release| release.name.starts_with("Kestrel")),
            "not in the usual Feed"
        );
    }
}
