//! The relay's own answers: one protobuf `Title` or `Titles` per request, built from the
//! upstream's JSON with `bowerbird-upstream` and stored gzipped. Clients read one format,
//! whichever upstream it came from.

use std::io::Write as _;
use std::time::Duration;

use bowerbird_metadata_types::metadata::TitleMetadata;
use bowerbird_metadata_types::title::Kind;
use bowerbird_upstream::relay::{self, OWN_FILM_PATHS, OWN_SHOW_PATHS};
use bowerbird_upstream::tmdb::{self, FindResponse, Movie, SearchResponse};
use bowerbird_upstream::tvdb::{
    Answer as Page, ByRemoteId, ENGLISH, Episode, EpisodePage, SearchResult, Series, season_type,
};
use hyper::StatusCode;
use hyper::body::Bytes;
use serde::de::DeserializeOwned;

use super::{ERROR_LIFETIME, How, Outcome, Refused, Relay, answer, decode, encode, holds, refused};
use crate::cache::{Entry, Meta};
use crate::encoding::{Unpack, gunzip};
use crate::metrics::add;
use crate::names::{CacheKey, UpstreamName};
use crate::upstream::{Budget, Conditional, FetchError, Share, Upstream};

/// Pages of one episode order read at most. TheTVDB serves 500 episodes a page; the longest
/// shows have a few thousand.
const MAX_PAGES: u32 = 40;

pub const CONTENT_TYPE: &str = "application/x-protobuf";

/// Whether a stored key is one of these answers.
pub fn is_own(key: &str) -> bool {
    key.split(' ')
        .nth(1)
        .is_some_and(|path| path.starts_with('@'))
}

/// Outside ids remembered as the upstream's own at once; past it a new one is not.
const MAX_IDS: usize = 100_000;

/// The upstream every show path reads: the mapping is TheTVDB's.
pub const SHOWS: &str = "tvdb";
/// The upstream every film path reads.
pub const FILMS: &str = "tmdb";

/// Every path `Ask::parse` takes, as `/about` rules: the prefix, its query names and the
/// upstream that serves it.
pub fn paths() -> impl Iterator<Item = (&'static str, &'static [&'static str], &'static str)> {
    let films = OWN_FILM_PATHS.iter().map(|prefix| (*prefix, FILMS));
    let shows = OWN_SHOW_PATHS.iter().map(|prefix| (*prefix, SHOWS));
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

/// What a film record appends: the fields the mapping reads, in one call.
const FILM_APPENDS: &str =
    "append_to_response=release_dates,external_ids,alternative_titles,keywords";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ask {
    SearchShow { q: String, year: Option<u32> },
    Show(ShowId),
    SearchFilm { q: String, year: Option<u32> },
    Film(FilmId),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FilmId {
    Tmdb(u64),
    /// `tt` and digits.
    Imdb(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShowId {
    Tvdb(u64),
    Tmdb(u64),
    /// `tt` and digits.
    Imdb(String),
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
            return Some((FILMS, film(id, query)));
        }
        let id = path.strip_prefix("/show/")?;
        Some((SHOWS, show(id, query)))
    }

    /// `@` keeps these apart from the pass-through keys, whose paths start with `/`.
    fn key(&self, upstream: &UpstreamName) -> CacheKey {
        let searched = |path, q: &str, year: &Option<u32>| {
            let year = year.map(|y| format!("&year={y}")).unwrap_or_default();
            CacheKey::new(upstream, path, &format!("q={}{year}", encode(q.as_bytes())))
        };
        let path = match self {
            Self::SearchShow { q, year } => return searched("@/search/show", q, year),
            Self::SearchFilm { q, year } => return searched("@/search/film", q, year),
            Self::Show(ShowId::Tvdb(id)) => format!("@/show/tvdb/{id}"),
            Self::Show(ShowId::Tmdb(id)) => format!("@/show/tmdb/{id}"),
            Self::Show(ShowId::Imdb(id)) => format!("@/show/imdb/{id}"),
            Self::Film(FilmId::Tmdb(id)) => format!("@/film/tmdb/{id}"),
            Self::Film(FilmId::Imdb(id)) => format!("@/film/imdb/{id}"),
        };
        CacheKey::new(upstream, &path, "")
    }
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

fn film(id: &str, query: &str) -> Result<Ask, Refused> {
    let (source, id) = id
        .split_once('/')
        .ok_or_else(|| not_found("unknown_path"))?;
    let found = match source {
        "tmdb" => digits(id).and_then(|d| d.parse().ok()).map(FilmId::Tmdb),
        "imdb" => imdb(id).map(FilmId::Imdb),
        _ => None,
    };
    let found = found.ok_or_else(|| not_found("unknown_path"))?;
    if !query.is_empty() {
        return Err(not_found("query"));
    }
    Ok(Ask::Film(found))
}

fn show(id: &str, query: &str) -> Result<Ask, Refused> {
    let (source, id) = id
        .split_once('/')
        .ok_or_else(|| not_found("unknown_path"))?;
    let found = match source {
        "tvdb" => digits(id).and_then(|d| d.parse().ok()).map(ShowId::Tvdb),
        "tmdb" => digits(id).and_then(|d| d.parse().ok()).map(ShowId::Tmdb),
        "imdb" => imdb(id).map(ShowId::Imdb),
        _ => None,
    };
    let found = found.ok_or_else(|| not_found("unknown_path"))?;
    if !query.is_empty() {
        return Err(not_found("query"));
    }
    Ok(Ask::Show(found))
}

enum Built {
    Title(Box<TitleMetadata>),
    Titles(Vec<TitleMetadata>),
}

/// The one place the answer format is chosen: protobuf, gzipped once.
fn pack(built: &Built) -> std::io::Result<Vec<u8>> {
    let bytes = match built {
        Built::Title(title) => relay::encode(title),
        Built::Titles(titles) => relay::encode_search(titles),
    };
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

/// Every result. Whether to serve only the first few waits.
fn served(results: Vec<TitleMetadata>) -> Vec<TitleMetadata> {
    results
}

/// One build's steps. The first may be refused at once. Later ones take turns with other
/// builds, draw on the build share and wait for it, but only while the call could still end
/// by `end`, so the answer goes out before the server's own timeout.
struct Build {
    end: Duration,
    steps: u32,
    turn: Option<tokio::sync::OwnedMutexGuard<()>>,
}

/// A failed call, and whether it would fail the same way again at once.
struct Failed {
    refusal: Refused,
    remember: bool,
}

impl From<Refused> for Failed {
    fn from(refusal: Refused) -> Self {
        Self {
            refusal,
            remember: false,
        }
    }
}

/// A build that could not end in time. Its pages are kept, so asking again goes on from them.
fn unfinished(wait: Duration) -> Failed {
    refused(StatusCode::SERVICE_UNAVAILABLE, "unfinished", Some(wait)).into()
}

impl Relay {
    pub(super) async fn title(&self, ask: &Ask, upstream: &Upstream) -> Outcome {
        let key = ask.key(&upstream.name);
        // An outside id serves the answer kept under the upstream's own: one copy per title.
        if let Some(own) = self.known(&key) {
            return Box::pin(self.title(&own, upstream)).await;
        }
        if let Some(entry) = self.fresh(&key, upstream).await {
            return answer(entry, How::Hit);
        }
        self.flight(&key, || self.assemble(&key, ask, upstream))
            .await
    }

    async fn assemble(&self, key: &CacheKey, ask: &Ask, upstream: &Upstream) -> Outcome {
        if let Some(entry) = self.fresh(key, upstream).await {
            return answer(entry, How::Hit);
        }
        let now = self.deps.clock.now();
        let fallback = self.stale(key, upstream).await.filter(|e| {
            now.as_secs()
                < e.meta
                    .fresh_until
                    .saturating_add(upstream.max_stale.as_secs())
        });
        let serve = |refusal: Refused| {
            fallback
                .clone()
                .map_or(Outcome::Refused(refusal), |entry| answer(entry, How::Stale))
        };
        if let Some(refusal) = self.remembered(key, now) {
            return serve(refusal);
        }
        if let Some((_, wait)) = self.cap() {
            return serve(refused(
                StatusCode::SERVICE_UNAVAILABLE,
                "egress_soft_cap",
                Some(wait),
            ));
        }
        // A second to pack and send the answer.
        let end = now + self.request_timeout.saturating_sub(Duration::from_secs(1));
        let mut build = Build {
            end,
            steps: 0,
            turn: None,
        };
        let build = &mut build;
        let built = match ask {
            Ask::SearchShow { q, year } => self.search_shows(build, upstream, q, *year).await,
            Ask::Show(ShowId::Tvdb(id)) => self.show(build, upstream, *id).await,
            Ask::SearchFilm { q, year } => self.search_films(build, upstream, q, *year).await,
            Ask::Film(FilmId::Tmdb(id)) => self.film(build, upstream, *id).await,
            Ask::Show(ShowId::Tmdb(id)) => {
                let found = self.tvdb_id(build, upstream, &id.to_string()).await;
                return self.through(key, upstream, found, &serve).await;
            }
            Ask::Show(ShowId::Imdb(id)) => {
                let found = self.tvdb_id(build, upstream, id).await;
                return self.through(key, upstream, found, &serve).await;
            }
            Ask::Film(FilmId::Imdb(id)) => {
                let found = self.tmdb_film_id(build, upstream, id).await;
                return self.through(key, upstream, found, &serve).await;
            }
        };
        match built {
            Ok(Some(built)) => self
                .keep_built(key, upstream, built)
                .await
                .unwrap_or_else(&serve),
            Ok(None) => self.keep_not_found(key, upstream).await,
            Err(failed) => {
                if failed.remember {
                    self.remember(key, &failed.refusal, now);
                }
                serve(failed.refusal)
            }
        }
    }

    /// A title by an outside id, once `found` names it by the upstream's own id.
    async fn through(
        &self,
        key: &CacheKey,
        upstream: &Upstream,
        found: Result<Option<Ask>, Failed>,
        serve: &(dyn Fn(Refused) -> Outcome + Sync),
    ) -> Outcome {
        let own = match found {
            Ok(Some(own)) => own,
            Ok(None) => return self.keep_not_found(key, upstream).await,
            Err(failed) => {
                if failed.remember {
                    self.remember(key, &failed.refusal, self.deps.clock.now());
                }
                return serve(failed.refusal);
            }
        };
        self.know(key, &own, upstream);
        Box::pin(self.title(&own, upstream)).await
    }

    fn known(&self, key: &CacheKey) -> Option<Ask> {
        let now = self.deps.clock.now();
        let ids = self.ids.lock().unwrap_or_else(|p| p.into_inner());
        ids.get(key)
            .filter(|(_, until)| now < *until)
            .map(|(own, _)| own.clone())
    }

    /// Kept as long as an answer: an id moves between records rarely.
    fn know(&self, key: &CacheKey, own: &Ask, upstream: &Upstream) {
        let now = self.deps.clock.now();
        let mut ids = self.ids.lock().unwrap_or_else(|p| p.into_inner());
        if ids.len() >= MAX_IDS {
            ids.retain(|_, (_, until)| now < *until);
        }
        if ids.len() < MAX_IDS {
            ids.insert(key.clone(), (own.clone(), now + upstream.lifetime()));
        }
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
                false,
            )
            .await?;
        Ok(found
            .and_then(|page| page.data)
            .unwrap_or_default()
            .into_iter()
            .find_map(|record| record.series)
            .map(|series| Ask::Show(ShowId::Tvdb(series.id))))
    }

    async fn tmdb_film_id(
        &self,
        build: &mut Build,
        upstream: &Upstream,
        imdb: &str,
    ) -> Result<Option<Ask>, Failed> {
        let found: Option<FindResponse> = self
            .call(
                build,
                upstream,
                &format!("/find/{imdb}"),
                "external_source=imdb_id",
                false,
            )
            .await?;
        Ok(found
            .and_then(|found| found.movie_results.into_iter().next())
            .map(|film| Ask::Film(FilmId::Tmdb(film.id))))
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
            .call(build, upstream, "/search/movie", &query, true)
            .await?;
        let titles = found
            .map(|found| found.results)
            .unwrap_or_default()
            .into_iter()
            .map(|film| with_poster_url(film.into_metadata()))
            .collect();
        Ok(Some(Built::Titles(served(titles))))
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
                FILM_APPENDS,
                false,
            )
            .await?;
        Ok(film.map(|film| Built::Title(Box::new(with_poster_url(film.into_metadata())))))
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
        let found: Option<Page<Option<Vec<SearchResult>>>> =
            self.call(build, upstream, "/search", &query, true).await?;
        let titles = found
            .and_then(|page| page.data)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|show| show.into_metadata(Kind::Show))
            .collect();
        Ok(Some(Built::Titles(served(titles))))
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
                false,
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
        let title = series.into_metadata(Kind::Show, aired, orders);
        Ok(Some(Built::Title(Box::new(title))))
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
                .call(build, upstream, path, &format!("page={page}"), false)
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
        search: bool,
    ) -> Result<Option<T>, Failed> {
        // Kept under the pass-through key, so a build that fails or a later one reads a
        // page once. Search results are kept only as the built answer.
        let kept = (!search).then(|| CacheKey::new(&upstream.name, path, query));
        if let Some(entry) = match &kept {
            Some(key) => self.fresh(key, upstream).await,
            None => None,
        } {
            build.steps += 1;
            let encoded = entry.meta.content_encoding.is_some();
            let body = self.unpacked(encoded, entry.body).await?;
            return self.parsed(upstream, body).await.map(Some);
        }
        let first = build.steps == 0;
        if !first && build.turn.is_none() {
            build.turn = Some(upstream.queue.clone().lock_owned().await);
        }
        let share = match (search, first) {
            (true, _) => Some(Share::Search),
            (false, true) => None,
            (false, false) => Some(Share::Build),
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
            if !first {
                if late(wait) {
                    return Err(unfinished(wait.max(Duration::from_secs(1))));
                }
                self.deps.clock.sleep(wait).await;
                continue;
            }
            let reason = match budget {
                Budget::Search => "search_budget",
                Budget::All => "upstream_budget",
            };
            return Err(refused(StatusCode::SERVICE_UNAVAILABLE, reason, Some(wait)).into());
        }
        build.steps += 1;
        let now = self.deps.clock.now();
        let counters = self.metrics.of(Some(&upstream.name));
        let on_call = || add(&counters.upstream_calls, 1);
        let on_bytes = |bytes| self.egress.add(bytes, self.deps.clock.now());
        let fetched = upstream
            .fetch(
                path,
                query,
                &Conditional::default(),
                now,
                &on_call,
                &on_bytes,
            )
            .await;
        let fetched = match fetched {
            Ok(fetched) => fetched,
            Err(e) => {
                self.deps
                    .log
                    .line(&format!("upstream {}: {e}", upstream.name));
                let remember = matches!(
                    e,
                    FetchError::Timeout | FetchError::TooLarge(_) | FetchError::Unreachable(_)
                );
                let (status, reason) = match e {
                    FetchError::Timeout => (StatusCode::GATEWAY_TIMEOUT, "upstream_timeout"),
                    FetchError::TooLarge(_) => (StatusCode::BAD_GATEWAY, "too_large"),
                    _ => (StatusCode::BAD_GATEWAY, "upstream_error"),
                };
                return Err(Failed {
                    refusal: refused(status, reason, None),
                    remember,
                });
            }
        };
        if fetched.status == 404 {
            return Ok(None);
        }
        if !(200..300).contains(&fetched.status) {
            self.deps.log.line(&format!(
                "upstream {}: answered status {}",
                upstream.name, fetched.status
            ));
            return Err(refused(StatusCode::BAD_GATEWAY, "upstream_error", None).into());
        }
        let encoded = fetched.content_encoding.is_some();
        let body = self.unpacked(encoded, fetched.body.clone()).await?;
        // As on the pass-through paths: the kept page may be served there.
        if upstream.secrets().await.iter().any(|s| holds(&body, s)) {
            self.deps.log.line(&format!(
                "upstream {}: an answer carried the key and was refused",
                upstream.name
            ));
            return Err(refused(StatusCode::BAD_GATEWAY, "key_in_answer", None).into());
        }
        if let Some(key) = kept {
            let mut entry = self.entry(
                &key,
                upstream.lifetime(),
                fetched.status,
                "",
                fetched.content_encoding.as_deref(),
                fetched.body,
            );
            // As the pass-through stores it, so it can revalidate it there.
            entry.meta.content_type = fetched.content_type;
            entry.meta.etag = fetched.etag;
            entry.meta.last_modified = fetched.last_modified;
            self.store_entry(&entry).await;
        }
        self.parsed(upstream, body).await.map(Some)
    }

    async fn unpacked(&self, encoded: bool, body: Bytes) -> Result<Bytes, Failed> {
        let body = match encoded {
            true => gunzip(body, self.max_body).await,
            false => Ok(body),
        };
        body.map_err(|e| match e {
            Unpack::TooLarge => Failed {
                refusal: refused(StatusCode::BAD_GATEWAY, "too_large", None),
                remember: true,
            },
            Unpack::Damaged => refused(StatusCode::BAD_GATEWAY, "upstream_error", None).into(),
        })
    }

    async fn parsed<T: DeserializeOwned + Send + 'static>(
        &self,
        upstream: &Upstream,
        body: Bytes,
    ) -> Result<T, Failed> {
        let parsed = tokio::task::spawn_blocking(move || serde_json::from_slice::<T>(&body).ok())
            .await
            .ok()
            .flatten();
        parsed.ok_or_else(|| {
            self.deps.log.line(&format!(
                "upstream {}: an answer did not read as expected",
                upstream.name
            ));
            refused(StatusCode::BAD_GATEWAY, "upstream_error", None).into()
        })
    }

    async fn keep_built(
        &self,
        key: &CacheKey,
        upstream: &Upstream,
        built: Built,
    ) -> Result<Outcome, Refused> {
        let body = tokio::task::spawn_blocking(move || pack(&built))
            .await
            .ok()
            .and_then(Result::ok)
            .ok_or_else(|| refused(StatusCode::INTERNAL_SERVER_ERROR, "encoding", None))?;
        let entry = self.entry(
            key,
            upstream.lifetime(),
            200,
            CONTENT_TYPE,
            Some("gzip"),
            Bytes::from(body),
        );
        self.store_entry(&entry).await;
        Ok(answer(entry, How::Miss))
    }

    /// Kept as briefly as an upstream error, so a missing id cannot hammer the upstream.
    async fn keep_not_found(&self, key: &CacheKey, upstream: &Upstream) -> Outcome {
        let body = Bytes::from_static(br#"{"error":"not_found"}"#);
        let lifetime = ERROR_LIFETIME.min(upstream.lifetime());
        let entry = self.entry(key, lifetime, 404, "application/json", None, body);
        self.store_entry(&entry).await;
        answer(entry, How::Miss)
    }

    fn entry(
        &self,
        key: &CacheKey,
        lifetime: Duration,
        status: u16,
        content_type: &str,
        content_encoding: Option<&str>,
        body: Bytes,
    ) -> Entry {
        let secs = self.deps.clock.now().as_secs();
        Entry {
            meta: Meta {
                key: key.as_str().to_owned(),
                status,
                content_type: Some(content_type.to_owned()),
                content_encoding: content_encoding.map(str::to_owned),
                etag: None,
                last_modified: None,
                stored_at: secs,
                fresh_until: secs + lifetime.as_secs(),
                size: u64::try_from(body.len()).unwrap_or(u64::MAX),
            },
            body,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_reads_as_its_ask_or_its_refusal() {
        let ask = |path, query| Ask::parse(path, query).map(|(_, ask)| ask.map_err(|r| r.reason));
        assert_eq!(ask("/tvdb/series/1", None), None, "a pass-through path");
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
        assert_eq!(
            ask("/film/tvdb/1", None),
            Some(Err("unknown_path")),
            "films are TMDB's"
        );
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
        let name = UpstreamName::parse("tvdb").unwrap();
        let key = |query| match Ask::parse("/search/show", Some(query)) {
            Some((_, Ok(ask))) => ask.key(&name),
            _ => panic!("{query}"),
        };
        assert_eq!(
            key("q=+The+Swallows+&year=2019"),
            key("year=2019&q=The%20Swallows")
        );
    }
}
