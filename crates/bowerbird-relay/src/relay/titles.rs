//! The relay's own answers: one JSON `TitleMetadata` or list of Search rows per
//! request, built from the upstream's JSON with `bowerbird-upstream` and stored
//! gzipped. Clients read one format, whichever upstream it came from.

use std::collections::HashMap;
use std::io::Write as _;
use std::sync::Mutex;
use std::time::Duration;

use bowerbird_upstream::metadata_types::date;
use bowerbird_upstream::metadata_types::metadata::TitleMetadata;
use bowerbird_upstream::metadata_types::title::Kind;
use bowerbird_upstream::relay::{self, FILM_PATHS, SHOW_PATHS, TMDB_SHOW_PATHS};
use bowerbird_upstream::tmdb::{
    self, FILM_APPENDS, FindResponse, Movie, SHOW_APPENDS, SearchResponse, Show,
};
use bowerbird_upstream::tvdb::{
    Answer as Page, ByRemoteId, ENGLISH, Episode, EpisodePage, SearchResult, Series, SeriesId,
    season_type,
};
use hyper::StatusCode;
use hyper::body::Bytes;
use serde::de::DeserializeOwned;

use super::{
    Answer, ERROR_LIFETIME, Failed, Handler, How, Outcome, Refused, decode, encode, over_budget,
    refused,
};
use crate::encoding::gunzip;
use crate::names::CacheKey;
use crate::store::{Head, Row};
use crate::upstream::{Share, Upstream};

const DAY: u64 = 86_400;
const SEARCH_LIFETIME: u64 = DAY;
/// TMDB's terms allow six months; a change feed ends a row sooner.
const TITLE_LIFETIME: u64 = 180 * DAY;
/// A Title out for no longer than [`RECENT_DAYS`], to come, or with no date.
const RECENT_LIFETIME: u64 = 30 * DAY;
const RECENT_DAYS: i64 = 30;
/// Which Title an outside id names.
const ID_LIFETIME: u64 = 7 * DAY;

/// Pages of one episode order read at most. TheTVDB serves 500 episodes a page; the longest
/// shows have a few thousand.
const MAX_PAGES: u32 = 40;

/// How long the pages of a show that could not be built in time wait to be asked for again.
/// Shorter than a feed run's overlap (`feeds::OVERLAP`), so no change to them is missed.
const PAGES_LIFETIME: Duration = Duration::from_secs(300);
/// What those pages may take in memory.
const MAX_PAGE_BYTES: usize = 16 << 20;

/// The longest slug read; TheTVDB's own are far shorter.
const MAX_SLUG: usize = 200;

/// TheTVDB, which every `/show/` path reads.
pub const SHOWS: &str = "tvdb";
/// TMDB, which every `/film/` and `/tmdb-show/` path reads.
pub const FILMS: &str = "tmdb";

/// Every path `Ask::parse` takes, as `/about` rules: the prefix, its query names and the
/// upstream that serves it.
pub fn paths() -> impl Iterator<Item = (&'static str, &'static [&'static str], &'static str)> {
    let tmdb = FILM_PATHS.iter().chain(&TMDB_SHOW_PATHS);
    let films = tmdb.map(|prefix| (*prefix, FILMS));
    let shows = SHOW_PATHS.iter().map(|prefix| (*prefix, SHOWS));
    films.chain(shows).map(|(prefix, upstream)| {
        let query: &'static [&'static str] = match prefix.starts_with("/search/") {
            true => &["q", "year"],
            false => &[],
        };
        (prefix, query, upstream)
    })
}

/// TMDB answers a poster as a path; the served answer carries the whole URL, on the image
/// host and size Bowerbird uses with its own key.
const TMDB_IMAGES: &str = "https://image.tmdb.org/t/p/w342";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ask {
    SearchShow {
        q: String,
        year: Option<u32>,
    },
    Show(ShowId),
    SearchFilm {
        q: String,
        year: Option<u32>,
    },
    Film(FilmId),
    /// The show as TMDB lists it.
    TmdbShow(AtTmdb),
}

/// TMDB finds no film by a TheTVDB id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FilmId {
    Tmdb(u64),
    /// `tt` and digits.
    Imdb(String),
}

/// An id TMDB takes for a show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AtTmdb {
    Tmdb(u64),
    /// `tt` and digits.
    Imdb(String),
    Tvdb(u64),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShowId {
    Tvdb(u64),
    Tmdb(u64),
    /// `tt` and digits.
    Imdb(String),
    /// From a TheTVDB link.
    Slug(String),
}

impl Ask {
    /// `None` when the path is not one of these. Otherwise the upstream that serves it, and
    /// the ask or its refusal.
    pub fn parse(path: &str, query: Option<&str>) -> Option<(&'static str, Result<Self, Refused>)> {
        let query = query.unwrap_or_default();
        match path {
            "/search/show" => {
                let ask = search(query).map(|(q, year)| Self::SearchShow { q, year });
                return Some((SHOWS, ask));
            }
            "/search/film" => {
                let ask = search(query).map(|(q, year)| Self::SearchFilm { q, year });
                return Some((FILMS, ask));
            }
            _ => {}
        }
        if let Some(id) = path.strip_prefix("/film/") {
            return Some((FILMS, by_id(id, query, film_id).map(Self::Film)));
        }
        if let Some(id) = path.strip_prefix("/tmdb-show/") {
            return Some((FILMS, by_id(id, query, tmdb_takes).map(Self::TmdbShow)));
        }
        let id = path.strip_prefix("/show/")?;
        Some((SHOWS, by_id(id, query, show_id).map(Self::Show)))
    }

    /// The path and query it is asked by, in one spelling. A Title's is also its cache tag.
    pub(super) fn key(&self) -> CacheKey {
        let searched = |path, q: &str, year: &Option<u32>| {
            let year = year.map(|y| format!("&year={y}")).unwrap_or_default();
            format!("{path}?q={}{year}", encode(q.as_bytes()))
        };
        CacheKey::own(match self {
            Self::SearchShow { q, year } => searched("/search/show", q, year),
            Self::SearchFilm { q, year } => searched("/search/film", q, year),
            Self::Show(ShowId::Tvdb(id)) => format!("/show/tvdb/{id}"),
            Self::Show(ShowId::Tmdb(id)) => format!("/show/tmdb/{id}"),
            Self::Show(ShowId::Imdb(id)) => format!("/show/imdb/{id}"),
            Self::Show(ShowId::Slug(slug)) => format!("/show/slug/{slug}"),
            Self::Film(FilmId::Tmdb(id)) => format!("/film/tmdb/{id}"),
            Self::Film(FilmId::Imdb(id)) => format!("/film/imdb/{id}"),
            Self::TmdbShow(AtTmdb::Tmdb(id)) => format!("/tmdb-show/tmdb/{id}"),
            Self::TmdbShow(AtTmdb::Imdb(id)) => format!("/tmdb-show/imdb/{id}"),
            Self::TmdbShow(AtTmdb::Tvdb(id)) => format!("/tmdb-show/tvdb/{id}"),
        })
    }
}

/// The key of the Title a result names.
fn tag(title: &TitleMetadata) -> Option<String> {
    let ask = match title.kind.is_show() {
        true => Ask::Show(ShowId::Tvdb(title.ids.tvdb_id?)),
        false => Ask::Film(FilmId::Tmdb(title.ids.tmdb_id?)),
    };
    Some(ask.key().as_str().to_owned())
}

fn not_found(reason: &'static str) -> Refused {
    refused(StatusCode::NOT_FOUND, reason, None)
}

fn search(query: &str) -> Result<(String, Option<u32>), Refused> {
    let (mut q, mut year) = (None, None);
    for pair in query.split('&').filter(|p| !p.is_empty()) {
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        let value = String::from_utf8(decode(value)).map_err(|_| not_found("query"))?;
        let slot = match decode(name).as_slice() {
            b"q" => &mut q,
            b"year" => &mut year,
            _ => return Err(not_found("query")),
        };
        if slot.replace(value).is_some() {
            return Err(not_found("query"));
        }
    }
    let q = q.map(|q| relay::spelled(&q)).filter(|q| !q.is_empty());
    let q = q.ok_or_else(|| not_found("query"))?;
    if q.chars().count() > relay::MAX_SEARCH {
        return Err(refused(StatusCode::BAD_REQUEST, "query_too_long", None));
    }
    let year = match year {
        Some(year) if year.len() == 4 => Some(year.parse().map_err(|_| not_found("query"))?),
        Some(_) => return Err(not_found("query")),
        None => None,
    };
    Ok((q, year))
}

fn digits(s: &str) -> Option<&str> {
    (!s.is_empty() && s.len() <= 19 && s.bytes().all(|b| b.is_ascii_digit())).then_some(s)
}

fn imdb(id: &str) -> Option<String> {
    id.strip_prefix("tt")
        .and_then(digits)
        .map(|_| id.to_owned())
}

fn number(id: &str) -> Option<u64> {
    digits(id)?.parse().ok()
}

fn slug(slug: &str) -> Option<String> {
    let fits = slug.len() <= MAX_SLUG
        && slug
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && slug.bytes().any(|b| b != b'-');
    fits.then(|| slug.to_owned())
}

fn film_id(source: &str, id: &str) -> Option<FilmId> {
    match source {
        "tmdb" => number(id).map(FilmId::Tmdb),
        "imdb" => imdb(id).map(FilmId::Imdb),
        _ => None,
    }
}

fn tmdb_takes(source: &str, id: &str) -> Option<AtTmdb> {
    match source {
        "tmdb" => number(id).map(AtTmdb::Tmdb),
        "imdb" => imdb(id).map(AtTmdb::Imdb),
        "tvdb" => number(id).map(AtTmdb::Tvdb),
        _ => None,
    }
}

fn show_id(source: &str, id: &str) -> Option<ShowId> {
    match source {
        "tvdb" => number(id).map(ShowId::Tvdb),
        "tmdb" => number(id).map(ShowId::Tmdb),
        "imdb" => imdb(id).map(ShowId::Imdb),
        "slug" => slug(id).map(ShowId::Slug),
        _ => None,
    }
}

/// `path` is a source and its id: `tmdb/1`.
fn by_id<T>(path: &str, query: &str, read: fn(&str, &str) -> Option<T>) -> Result<T, Refused> {
    let found = path
        .split_once('/')
        .and_then(|(source, id)| read(source, id))
        .ok_or_else(|| not_found("unknown_path"))?;
    if !query.is_empty() {
        return Err(not_found("query"));
    }
    Ok(found)
}

enum Built {
    Title {
        title: Box<TitleMetadata>,
        /// See [`Head`].
        seasons: Vec<u64>,
        episodes: Vec<u64>,
    },
    Titles(Vec<TitleMetadata>),
}

impl Built {
    /// TMDB's, whose feed names no season or episode.
    fn tmdb(title: TitleMetadata) -> Self {
        Self::Title {
            title: Box::new(with_poster_url(title)),
            seasons: Vec::new(),
            episodes: Vec::new(),
        }
    }

    /// Seconds it is kept from `today`, in days since 1970.
    fn lifetime(&self, today: i64) -> u64 {
        let Self::Title { title, .. } = self else {
            return SEARCH_LIFETIME;
        };
        let dates = title.parts.iter().map(|part| &part.release_dates);
        let first = dates
            .flat_map(|d| [&d.cinema, &d.digital, &d.physical, &d.air])
            .filter_map(|date| date::days(date.as_deref()?))
            .min();
        match first {
            Some(first) if first + RECENT_DAYS < today => TITLE_LIFETIME,
            _ => RECENT_LIFETIME,
        }
    }
}

/// The one place the answer format is chosen: JSON, gzipped once.
fn pack(built: &Built) -> std::io::Result<Vec<u8>> {
    let bytes = match built {
        Built::Title { title, .. } => relay::encode(title),
        Built::Titles(titles) => relay::encode_search(titles),
    }
    .map_err(std::io::Error::other)?;
    let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    gzip.write_all(&bytes)?;
    gzip.finish()
}

fn with_poster_url(mut title: TitleMetadata) -> TitleMetadata {
    title.poster = title.poster.map(|poster| match poster.starts_with('/') {
        true => format!("{TMDB_IMAGES}{poster}"),
        false => poster,
    });
    title
}

/// One build's steps. The first may be refused at once. Later ones take turns with other
/// builds, draw on the build share and wait for it, but only while the call could still end
/// by `end`, so the answer goes out before the server's own timeout.
struct Build {
    end: Duration,
    steps: u32,
    turn: Option<tokio::sync::OwnedMutexGuard<()>>,
    /// When the first of its pages was asked for.
    asked_at: Duration,
    /// Its pages in [`Unfinished`].
    pages: Vec<CacheKey>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Call {
    Search,
    Lookup,
    /// One of a show's many pages, kept until the show is built.
    Page,
}

/// The pages of shows not built yet, as the upstream sent them.
#[derive(Default)]
pub(super) struct Unfinished(Mutex<HashMap<CacheKey, KeptPage>>);

#[derive(Clone)]
struct KeptPage {
    body: Bytes,
    gzip: bool,
    asked_at: Duration,
}

impl Unfinished {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<CacheKey, KeptPage>> {
        self.0.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn get(&self, key: &CacheKey, now: Duration) -> Option<KeptPage> {
        let mut pages = self.lock();
        pages.retain(|_, page| now < page.asked_at + PAGES_LIFETIME);
        pages.get(key).cloned()
    }

    fn keep(&self, key: CacheKey, page: KeptPage) {
        let mut pages = self.lock();
        let held: usize = pages.values().map(|page| page.body.len()).sum();
        if held + page.body.len() <= MAX_PAGE_BYTES {
            pages.insert(key, page);
        }
    }

    fn forget(&self, keys: &[CacheKey]) {
        let mut pages = self.lock();
        for key in keys {
            pages.remove(key);
        }
    }
}

/// The upstream answered, with an error or with what does not read.
fn bad_answer() -> Failed {
    Failed {
        refusal: refused(StatusCode::BAD_GATEWAY, "upstream_error", None),
        remember: ERROR_LIFETIME,
    }
}

/// A build that could not end in time. Its pages are kept, so asking again goes on from them.
fn unfinished(wait: Duration) -> Failed {
    refused(StatusCode::SERVICE_UNAVAILABLE, "unfinished", Some(wait)).into()
}

impl Handler {
    pub(super) async fn title(&self, ask: &Ask, upstream: &Upstream) -> Outcome {
        let key = ask.key();
        self.flights
            .share(&key, || self.assemble(&key, ask, upstream))
            .await
    }

    async fn assemble(&self, key: &CacheKey, ask: &Ask, upstream: &Upstream) -> Outcome {
        let now = self.deps.clock.now();
        if let Some(outcome) = self.remembered(key, now) {
            return outcome;
        }
        if let Some(row) = self.read_row(key).await {
            let Some(names) = &row.head.names else {
                let until = Some(row.head.expires_at);
                return built_answer(How::Hit, row, until);
            };
            if let Some((_, Ok(own))) = Ask::parse(names, None) {
                let until = Some(row.head.expires_at);
                return self.through(key, &own, until, upstream).await;
            }
        }
        if let Some((_, wait)) = self.cap() {
            let unavailable = StatusCode::SERVICE_UNAVAILABLE;
            return Outcome::Refused(refused(unavailable, "egress_soft_cap", Some(wait)));
        }
        let mut build = Build {
            // A second to pack and send the answer.
            end: now + self.request_timeout.saturating_sub(Duration::from_secs(1)),
            steps: 0,
            turn: None,
            asked_at: now,
            pages: Vec::new(),
        };
        let build = &mut build;
        let found = match ask {
            Ask::Show(ShowId::Tmdb(id)) => self.tvdb_id(build, upstream, &id.to_string()).await,
            Ask::Show(ShowId::Imdb(id)) => self.tvdb_id(build, upstream, id).await,
            Ask::Show(ShowId::Slug(slug)) => self.tvdb_id_of_slug(build, upstream, slug).await,
            Ask::Film(FilmId::Imdb(id)) => {
                let found = self.find(build, upstream, id, "imdb_id").await;
                found.map(film_found)
            }
            Ask::TmdbShow(AtTmdb::Imdb(id)) => {
                let found = self.find(build, upstream, id, "imdb_id").await;
                found.map(show_found)
            }
            Ask::TmdbShow(AtTmdb::Tvdb(id)) => {
                let found = self.find(build, upstream, &id.to_string(), "tvdb_id").await;
                found.map(show_found)
            }
            _ => {
                let built = match ask {
                    Ask::SearchShow { q, year } => {
                        self.search_shows(build, upstream, q, *year).await
                    }
                    Ask::SearchFilm { q, year } => {
                        self.search_films(build, upstream, q, *year).await
                    }
                    Ask::Show(ShowId::Tvdb(id)) => self.show(build, upstream, *id).await,
                    Ask::Film(FilmId::Tmdb(id)) => self.film(build, upstream, *id).await,
                    Ask::TmdbShow(AtTmdb::Tmdb(id)) => self.tmdb_show(build, upstream, *id).await,
                    // Matched above.
                    Ask::Show(_) | Ask::Film(_) | Ask::TmdbShow(_) => Ok(None),
                };
                return match built {
                    Ok(Some(built)) => self.keep_built(key, build, built).await,
                    Ok(None) => self.keep_not_found(key),
                    Err(failed) => self.fail(key, failed),
                };
            }
        };
        let own = match found {
            Ok(Some(own)) => own,
            Ok(None) => return self.keep_not_found(key),
            Err(failed) => return self.fail(key, failed),
        };
        let asked_at = build.asked_at.as_secs();
        let head = Head {
            key: key.as_str().to_owned(),
            // `through` adds its own to the Title's.
            tags: Vec::new(),
            asked_at,
            expires_at: asked_at + ID_LIFETIME,
            names: Some(own.key().as_str().to_owned()),
            seasons: Vec::new(),
            episodes: Vec::new(),
            size: 0,
        };
        let body = Bytes::new();
        let until = self.write_row(Row { head, body }).await;
        self.through(key, &own, until, upstream).await
    }

    /// The Title an outside id names, kept no longer than the id's own row.
    async fn through(
        &self,
        key: &CacheKey,
        own: &Ask,
        until: Option<u64>,
        upstream: &Upstream,
    ) -> Outcome {
        let mut outcome = Box::pin(self.title(own, upstream)).await;
        if let Outcome::Answer(answer) = &mut outcome {
            answer.keep_until = answer.keep_until.zip(until).map(|(a, b)| a.min(b));
            answer.tags.push(key.as_str().to_owned());
        }
        outcome
    }

    async fn tvdb_id(
        &self,
        build: &mut Build,
        upstream: &Upstream,
        remote: &str,
    ) -> Result<Option<Ask>, Failed> {
        let found: Option<Page<Option<Vec<ByRemoteId>>>> = self
            .call(
                build,
                upstream,
                &format!("/search/remoteid/{remote}"),
                "",
                Call::Lookup,
            )
            .await?;
        Ok(found
            .and_then(|page| page.data)
            .unwrap_or_default()
            .into_iter()
            .find_map(|record| record.series)
            .map(|series| Ask::Show(ShowId::Tvdb(series.id))))
    }

    async fn tvdb_id_of_slug(
        &self,
        build: &mut Build,
        upstream: &Upstream,
        slug: &str,
    ) -> Result<Option<Ask>, Failed> {
        let path = format!("/series/slug/{slug}");
        let found: Option<Page<SeriesId>> =
            self.call(build, upstream, &path, "", Call::Lookup).await?;
        Ok(found.map(|page| Ask::Show(ShowId::Tvdb(page.data.id))))
    }

    /// What TMDB has under another source's id.
    async fn find(
        &self,
        build: &mut Build,
        upstream: &Upstream,
        id: &str,
        source: &str,
    ) -> Result<Option<FindResponse>, Failed> {
        let query = format!("external_source={source}");
        self.call(
            build,
            upstream,
            &format!("/find/{id}"),
            &query,
            Call::Lookup,
        )
        .await
    }

    async fn search_films(
        &self,
        build: &mut Build,
        upstream: &Upstream,
        q: &str,
        year: Option<u32>,
    ) -> Result<Option<Built>, Failed> {
        let year = year.map(|y| format!("&year={y}")).unwrap_or_default();
        let query = format!("query={}{year}", encode(q.as_bytes()));
        let found: Option<SearchResponse<tmdb::SearchResult>> = self
            .call(build, upstream, "/search/movie", &query, Call::Search)
            .await?;
        let titles = found
            .map(|found| found.results)
            .unwrap_or_default()
            .into_iter()
            .map(|film| with_poster_url(film.into_metadata()))
            .collect();
        Ok(Some(Built::Titles(titles)))
    }

    async fn film(
        &self,
        build: &mut Build,
        upstream: &Upstream,
        id: u64,
    ) -> Result<Option<Built>, Failed> {
        let film: Option<Movie> = self
            .call(
                build,
                upstream,
                &format!("/movie/{id}"),
                &format!("append_to_response={FILM_APPENDS}"),
                Call::Lookup,
            )
            .await?;
        Ok(film.map(|film| Built::tmdb(film.into_metadata())))
    }

    /// The show as TMDB lists it: its record, then its seasons many to a call.
    async fn tmdb_show(
        &self,
        build: &mut Build,
        upstream: &Upstream,
        id: u64,
    ) -> Result<Option<Built>, Failed> {
        let path = format!("/tv/{id}");
        let query = |appends: &str| format!("append_to_response={appends}");
        let show: Option<Show> = self
            .call(build, upstream, &path, &query(SHOW_APPENDS), Call::Page)
            .await?;
        let Some(show) = show else {
            return Ok(None);
        };
        let mut seasons = Vec::new();
        for appends in show.season_appends() {
            let appended: Option<HashMap<String, serde_json::Value>> = self
                .call(build, upstream, &path, &query(&appends), Call::Page)
                .await?;
            let read = tmdb::appended_seasons(appended.unwrap_or_default(), &appends);
            seasons.extend(read.map_err(|_| self.unread(upstream))?);
        }
        Ok(Some(Built::tmdb(show.into_metadata(Kind::Show, seasons))))
    }

    async fn search_shows(
        &self,
        build: &mut Build,
        upstream: &Upstream,
        q: &str,
        year: Option<u32>,
    ) -> Result<Option<Built>, Failed> {
        let year = year.map(|y| format!("&year={y}")).unwrap_or_default();
        let query = format!("query={}&type=series{year}", encode(q.as_bytes()));
        let found: Option<Page<Option<Vec<SearchResult>>>> = self
            .call(build, upstream, "/search", &query, Call::Search)
            .await?;
        let titles = found
            .and_then(|page| page.data)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|show| show.into_metadata(Kind::Show))
            .collect();
        Ok(Some(Built::Titles(titles)))
    }

    /// The record, then every page of the aired order and of each other order it names.
    async fn show(
        &self,
        build: &mut Build,
        upstream: &Upstream,
        id: u64,
    ) -> Result<Option<Built>, Failed> {
        let series: Option<Page<Series>> = self
            .call(
                build,
                upstream,
                &format!("/series/{id}/extended"),
                "meta=translations&short=true",
                Call::Page,
            )
            .await?;
        let Some(series) = series else {
            return Ok(None);
        };
        let series = series.data;
        let aired = self
            .episodes(
                build,
                upstream,
                &format!("/series/{id}/episodes/official/{ENGLISH}"),
            )
            .await?;
        let mut orders = Vec::new();
        for order in series.orders() {
            let path = format!("/series/{id}/episodes/{}", season_type(order));
            orders.push((order, self.episodes(build, upstream, &path).await?));
        }
        let seasons = series.seasons.iter().filter_map(|s| s.id).collect();
        let listed = aired.iter().chain(orders.iter().flat_map(|(_, e)| e));
        let mut episodes: Vec<u64> = listed.map(|episode| episode.id).collect();
        episodes.sort_unstable();
        episodes.dedup();
        Ok(Some(Built::Title {
            title: Box::new(series.into_metadata(Kind::Show, aired, orders)),
            seasons,
            episodes,
        }))
    }

    async fn episodes(
        &self,
        build: &mut Build,
        upstream: &Upstream,
        path: &str,
    ) -> Result<Vec<Episode>, Failed> {
        let mut episodes = Vec::new();
        for page in 0..MAX_PAGES {
            let answer: Option<Page<EpisodePage>> = self
                .call(build, upstream, path, &format!("page={page}"), Call::Page)
                .await?;
            let Some(answer) = answer else {
                return Ok(episodes);
            };
            let more = answer.has_next();
            episodes.extend(answer.data.episodes);
            if !more {
                return Ok(episodes);
            }
        }
        self.deps.log.line(&format!(
            "upstream {}: a show lists more than {MAX_PAGES} pages of episodes",
            upstream.name
        ));
        Err(refused(StatusCode::BAD_GATEWAY, "upstream_error", None).into())
    }

    /// One upstream call under the budget, read as `T`. A 404 is `None`.
    async fn call<T: DeserializeOwned + Send + 'static>(
        &self,
        build: &mut Build,
        upstream: &Upstream,
        path: &str,
        query: &str,
        call: Call,
    ) -> Result<Option<T>, Failed> {
        let key = (call == Call::Page).then(|| CacheKey::new(&upstream.name, path, query));
        let first = build.steps == 0;
        build.steps += 1;
        if let Some(key) = &key {
            build.pages.push(key.clone());
            if let Some(page) = self.unfinished.get(key, self.deps.clock.now()) {
                build.asked_at = build.asked_at.min(page.asked_at);
                let body = match page.gzip {
                    true => gunzip(page.body, self.max_body).await.ok(),
                    false => Some(page.body),
                };
                // It unpacked when it was kept.
                let body = body.unwrap_or_default();
                return self.parsed(upstream, body).await.map(Some);
            }
        }
        if !first && build.turn.is_none() {
            build.turn = Some(upstream.queue.clone().lock_owned().await);
        }
        let share = match (call, first) {
            (Call::Search, _) => Some(Share::Search),
            (_, true) => None,
            (_, false) => Some(Share::Build),
        };
        loop {
            let now = self.deps.clock.now();
            let late = |wait: Duration| now + wait + upstream.timeout > build.end;
            if !first && late(Duration::ZERO) {
                return Err(unfinished(Duration::from_secs(1)));
            }
            let Err((budget, wait)) = upstream.admit(share, now) else {
                break;
            };
            if first {
                return Err(over_budget((budget, wait)).into());
            }
            if late(wait) {
                return Err(unfinished(wait.max(Duration::from_secs(1))));
            }
            self.deps.clock.sleep(wait).await;
        }
        let asked_at = self.deps.clock.now();
        let (fetched, body) = self.ask(upstream, path, query).await?;
        if fetched.status == 404 {
            return Ok(None);
        }
        if !(200..300).contains(&fetched.status) {
            self.deps.log.line(&format!(
                "upstream {}: answered status {}",
                upstream.name, fetched.status
            ));
            return Err(bad_answer());
        }
        if let Some(key) = key {
            let page = KeptPage {
                body: fetched.body,
                gzip: fetched.content_encoding.is_some(),
                asked_at,
            };
            self.unfinished.keep(key, page);
        }
        self.parsed(upstream, body).await.map(Some)
    }

    pub(super) async fn parsed<T: DeserializeOwned + Send + 'static>(
        &self,
        upstream: &Upstream,
        body: Bytes,
    ) -> Result<T, Failed> {
        let parsed = tokio::task::spawn_blocking(move || serde_json::from_slice::<T>(&body).ok())
            .await
            .ok()
            .flatten();
        parsed.ok_or_else(|| self.unread(upstream))
    }

    fn unread(&self, upstream: &Upstream) -> Failed {
        self.deps.log.line(&format!(
            "upstream {}: an answer did not read as expected",
            upstream.name
        ));
        bad_answer()
    }

    async fn keep_built(&self, key: &CacheKey, build: &Build, built: Built) -> Outcome {
        self.unfinished.forget(&build.pages);
        let asked_at = build.asked_at.as_secs();
        let today = i64::try_from(asked_at / DAY).unwrap_or(i64::MAX);
        let expires_at = asked_at + built.lifetime(today);
        let packed = tokio::task::spawn_blocking(move || pack(&built).map(|body| (body, built)));
        let Some((body, built)) = packed.await.ok().and_then(Result::ok) else {
            let failed = StatusCode::INTERNAL_SERVER_ERROR;
            return Outcome::Refused(refused(failed, "encoding", None));
        };
        let (tags, seasons, episodes) = match built {
            Built::Title {
                seasons, episodes, ..
            } => (vec![key.as_str().to_owned()], seasons, episodes),
            Built::Titles(titles) => {
                let tags = titles.iter().filter_map(tag).collect();
                (tags, Vec::new(), Vec::new())
            }
        };
        let row = Row {
            head: Head {
                key: key.as_str().to_owned(),
                tags,
                asked_at,
                expires_at,
                names: None,
                seasons,
                episodes,
                size: u64::try_from(body.len()).unwrap_or(u64::MAX),
            },
            body: Bytes::from(body),
        };
        let until = self.write_row(row.clone()).await;
        built_answer(How::Miss, row, until)
    }

    fn keep_not_found(&self, key: &CacheKey) -> Outcome {
        let mut answer = Answer {
            how: How::Hit,
            status: 404,
            gzip: false,
            body: Bytes::from_static(br#"{"error":"not_found"}"#),
            keep_until: None,
            tags: Vec::new(),
        };
        self.remember(key, Outcome::Answer(answer.clone()), ERROR_LIFETIME);
        answer.how = How::Miss;
        Outcome::Answer(answer)
    }
}

fn film_found(found: Option<FindResponse>) -> Option<Ask> {
    let film = found?.movie_results.into_iter().next()?;
    Some(Ask::Film(FilmId::Tmdb(film.id)))
}

fn show_found(found: Option<FindResponse>) -> Option<Ask> {
    let show = found?.tv_results.into_iter().next()?;
    Some(Ask::TmdbShow(AtTmdb::Tmdb(show.id)))
}

fn built_answer(how: How, row: Row, keep_until: Option<u64>) -> Outcome {
    Outcome::Answer(Answer {
        how,
        status: 200,
        gzip: true,
        body: row.body,
        keep_until,
        tags: row.head.tags,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_reads_as_its_ask_or_its_refusal() {
        let ask = |path, query| Ask::parse(path, query).map(|(_, ask)| ask.map_err(|r| r.reason));
        assert_eq!(ask("/tvdb/series/1", None), None, "no path of the relay's");
        assert_eq!(
            ask("/search/show", Some("q=The%20%20Swallows&year=2019")),
            Some(Ok(Ask::SearchShow {
                q: "the swallows".to_owned(),
                year: Some(2019)
            }))
        );
        let long = format!("q={}", "a".repeat(201));
        assert_eq!(
            ask("/search/show", Some(long.as_str())),
            Some(Err("query_too_long"))
        );
        let at_most = format!("q={}", "é".repeat(200));
        assert!(
            matches!(ask("/search/show", Some(at_most.as_str())), Some(Ok(_))),
            "200 characters"
        );
        assert_eq!(
            ask("/search/show", Some("q=+")),
            Some(Err("query")),
            "an empty q"
        );
        assert_eq!(
            ask("/search/show", Some("q=a&q=b")),
            Some(Err("query")),
            "a repeat"
        );
        assert_eq!(
            ask("/search/show", Some("q=a&type=x")),
            Some(Err("query")),
            "an unknown name"
        );
        assert_eq!(
            ask("/search/show", Some("q=a&year=19")),
            Some(Err("query")),
            "a short year"
        );
        assert_eq!(
            ask("/show/tvdb/81001", None),
            Some(Ok(Ask::Show(ShowId::Tvdb(81001))))
        );
        assert_eq!(
            ask("/show/tmdb/91001", None),
            Some(Ok(Ask::Show(ShowId::Tmdb(91001))))
        );
        assert_eq!(
            ask("/show/imdb/tt0810010", None),
            Some(Ok(Ask::Show(ShowId::Imdb("tt0810010".to_owned()))))
        );
        assert_eq!(
            ask("/show/imdb/0810010", None),
            Some(Err("unknown_path")),
            "no tt"
        );
        assert_eq!(
            ask("/show/tvdb/8a", None),
            Some(Err("unknown_path")),
            "not digits"
        );
        assert_eq!(
            ask("/show/tvdb/1", Some("x=1")),
            Some(Err("query")),
            "no query"
        );
        assert_eq!(ask("/show/anidb/1", None), Some(Err("unknown_path")));
        assert_eq!(
            ask("/search/film", Some("q=Keeper&year=2018")),
            Some(Ok(Ask::SearchFilm {
                q: "keeper".to_owned(),
                year: Some(2018)
            }))
        );
        assert_eq!(
            ask("/film/tmdb/9200001", None),
            Some(Ok(Ask::Film(FilmId::Tmdb(9200001))))
        );
        assert_eq!(
            ask("/film/imdb/tt0920001", None),
            Some(Ok(Ask::Film(FilmId::Imdb("tt0920001".to_owned()))))
        );
        assert_eq!(ask("/film/tvdb/1", None), Some(Err("unknown_path")));
        assert_eq!(
            ask("/tmdb-show/imdb/tt0810010", None),
            Some(Ok(Ask::TmdbShow(AtTmdb::Imdb("tt0810010".to_owned()))))
        );
        assert_eq!(
            ask("/show/slug/9-1-1", None),
            Some(Ok(Ask::Show(ShowId::Slug("9-1-1".to_owned()))))
        );
        for path in [
            "/show/slug/",
            "/show/slug/-",
            "/show/slug/The-Swallows",
            "/show/slug/a/b",
            "/show/slug/..",
            "/show/slug/a%2Fb",
        ] {
            assert_eq!(ask(path, None), Some(Err("unknown_path")), "{path}");
        }
    }

    #[test]
    fn only_a_poster_path_gets_the_host() {
        let poster = |poster: &str| {
            let film: Movie =
                serde_json::from_str(include_str!("../../tests/fixtures/tmdb-movie.json"))
                    .expect("the fixture");
            let mut title = film.into_metadata();
            title.poster = Some(poster.to_owned());
            with_poster_url(title).poster
        };
        assert_eq!(
            poster("/keeper.jpg").as_deref(),
            Some("https://image.tmdb.org/t/p/w342/keeper.jpg")
        );
        let whole = "https://images.example/keeper.jpg";
        assert_eq!(poster(whole).as_deref(), Some(whole));
        assert_eq!(poster("").as_deref(), Some(""));
    }

    #[test]
    fn spellings_of_one_search_share_a_key() {
        let key = |query| match Ask::parse("/search/show", Some(query)) {
            Some((_, Ok(ask))) => ask.key(),
            _ => panic!("{query}"),
        };
        assert_eq!(
            key("q=+The+Swallows+&year=2019"),
            key("year=2019&q=The%20Swallows")
        );
    }
}
