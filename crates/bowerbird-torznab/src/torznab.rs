use std::collections::HashSet;

use bowerbird_core::id::IndexerId;
use bowerbird_core::plugin::{FeedPage, FetchedLink, IndexerProtocol, PageToken, SearchQuery};
use bowerbird_core::title::imdb_id;
use bowerbird_core::{Access, Kind, OperationError, Release};
use bowerbird_http::{HttpClient, HttpError, RateLimitKey};
use bowerbird_secrets::Plaintext;
use futures::FutureExt as _;
use futures::future::BoxFuture;
use reqwest::Method;
use reqwest::header::HeaderMap;
use tokio::sync::OnceCell;
use url::Url;

use crate::capabilities::{Capabilities, parse_capabilities};
use crate::indexer::Indexer;
use crate::response::parse_releases;
use crate::torznab_error::TorznabError;

/// The page size we ask for when the Indexer does not say.
const DEFAULT_PAGE_SIZE: u32 = 100;

/// The Access name of an Indexer's `api_key`, as its links' markers spell it.
const API_KEY: &str = "api_key";

/// One configured Torznab Indexer. Its capabilities are fetched once, on first use.
pub struct Torznab {
    indexer_id: IndexerId,
    indexer: Indexer,
    api_url: Url,
    http: HttpClient,
    rate_limit_key: RateLimitKey,
    /// Its `api_key`, which an Indexer can echo into every download link.
    access: Access,
    api_key: Option<Plaintext>,
    capabilities: OnceCell<Capabilities>,
}

impl Torznab {
    /// Its rate limit is set by `Indexers`, from Config; built by hand, it runs under
    /// `http.indexer_rate_limit`.
    /// `api_key` is the value of the Secret `indexer.api_key` names.
    pub fn new(
        indexer_id: IndexerId,
        indexer: Indexer,
        http: HttpClient,
        api_key: Option<Plaintext>,
    ) -> Result<Self, TorznabError> {
        let mut base = Url::parse(&indexer.url)?;
        // Without the slash, `join` would replace the last segment instead of adding one.
        if !base.path().ends_with('/') {
            base.set_path(&format!("{}/", base.path()));
        }
        let access = match &api_key {
            Some(key) => Access::default().with(API_KEY, key.expose()),
            None => Access::default(),
        };
        Ok(Self {
            api_url: base.join("api")?,
            access,
            api_key,
            rate_limit_key: RateLimitKey::Indexer(indexer_id.clone()),
            indexer_id,
            indexer,
            http,
            capabilities: OnceCell::new(),
        })
    }

    pub async fn capabilities(&self) -> Result<&Capabilities, TorznabError> {
        self.capabilities
            .get_or_try_init(|| async {
                let body = self.get(&[("t", "caps".to_owned())]).await?;
                parse_capabilities(&body)
            })
            .await
    }

    /// Pages until one comes back short, adds nothing new, or `max_pages` is reached.
    pub async fn releases(&self, query: &SearchQuery) -> Result<Vec<Release>, TorznabError> {
        let capabilities = self.capabilities().await?;
        let page_size = capabilities
            .limit_max
            .unwrap_or(DEFAULT_PAGE_SIZE)
            .clamp(1, DEFAULT_PAGE_SIZE);
        let mut params = search_params(capabilities, query);
        params.push(("limit", page_size.to_string()));
        params.push(("extended", "1".to_owned()));

        let mut releases = Vec::new();
        // Some Indexers ignore `offset` and send the first page again.
        let mut seen_links = HashSet::new();
        for page in 0..self.indexer.max_pages {
            let mut page_params = params.clone();
            page_params.push(("offset", (page * page_size).to_string()));
            let body = self.get(&page_params).await?;
            let found = parse_releases(
                &body,
                &self.indexer_id,
                &self.indexer.categories,
                &self.access,
            )?;
            let full = found.len() >= page_size as usize;
            let before = releases.len();
            for release in found {
                if seen_links.insert(release.link.as_str().to_owned()) {
                    releases.push(release);
                }
            }
            if !full || releases.len() == before {
                break;
            }
        }
        Ok(releases)
    }

    /// One page of the Feed: a search with no query over every Kind's categories, which
    /// Indexers answer newest first.
    pub async fn feed(&self, page: u32) -> Result<Vec<Release>, TorznabError> {
        let capabilities = self.capabilities().await?;
        let page_size = capabilities
            .limit_max
            .unwrap_or(DEFAULT_PAGE_SIZE)
            .clamp(1, DEFAULT_PAGE_SIZE);
        let mut params = vec![("t", "search".to_owned())];
        let categories = offered_categories(capabilities, &[Kind::Film, Kind::Show, Kind::Anime]);
        if !categories.is_empty() {
            params.push(("cat", categories));
        }
        params.push(("limit", page_size.to_string()));
        params.push(("offset", page.saturating_mul(page_size).to_string()));
        params.push(("extended", "1".to_owned()));
        let body = self.get(&params).await?;
        parse_releases(
            &body,
            &self.indexer_id,
            &self.indexer.categories,
            &self.access,
        )
    }

    async fn get(&self, params: &[(&str, String)]) -> Result<String, TorznabError> {
        let mut url = self.api_url.clone();
        {
            let mut query = url.query_pairs_mut();
            query.extend_pairs(params);
            if let Some(key) = &self.api_key {
                query.append_pair("apikey", key.expose());
            }
        }
        let response = self
            .http
            .send_limited(
                &self.rate_limit_key,
                self.http.request(Method::GET, url.as_str()),
            )
            .await?;
        let status = response.status();
        let not_ok = HttpError::status(response.url(), status);
        let body = response.text().await.map_err(HttpError::from)?;
        if status.is_success() {
            return Ok(body);
        }
        // A refusal can come with an `<error>` body; prefer that.
        let refused = crate::document::parse(&body)
            .ok()
            .and_then(|document| crate::document::refusal(&document));
        Err(refused.unwrap_or_else(|| not_ok.into()))
    }
}

impl Torznab {
    /// `error` with the key marked wherever the Indexer echoed it, such as an `<error>`
    /// body quoting the request.
    pub fn redacted(&self, error: impl Into<OperationError>) -> OperationError {
        bowerbird_http::redact_error(error.into(), &self.access)
    }
}

impl IndexerProtocol for Torznab {
    fn search<'a>(
        &'a self,
        query: &'a SearchQuery,
    ) -> BoxFuture<'a, Result<Vec<Release>, OperationError>> {
        async move { self.releases(query).await.map_err(|e| self.redacted(e)) }.boxed()
    }

    fn fetch_link<'a>(
        &'a self,
        release: &'a Release,
    ) -> BoxFuture<'a, Result<FetchedLink, OperationError>> {
        async move {
            // Torznab signs in with the key in the link alone.
            let headers = HeaderMap::new();
            self.http
                .fetch_link(
                    &self.rate_limit_key,
                    &self.access,
                    &release.link,
                    &headers,
                    &|_| true,
                )
                .await
        }
        .boxed()
    }

    fn has_feed(&self) -> bool {
        self.indexer.feed
    }

    fn feed_interval_minutes(&self) -> Option<f64> {
        self.indexer.feed_interval_minutes
    }

    fn priority(&self) -> Option<u32> {
        self.indexer.priority
    }

    /// Pages by number until one comes back empty.
    fn feed_page<'a>(
        &'a self,
        next: Option<&'a PageToken>,
    ) -> BoxFuture<'a, Result<FeedPage, OperationError>> {
        let page = next.map_or(0, PageToken::as_number);
        async move {
            let releases = self.feed(page).await.map_err(|e| self.redacted(e))?;
            Ok(FeedPage::numbered(page, releases))
        }
        .boxed()
    }
}

/// The standard categories of `kinds` the Indexer lists, comma-separated; all of them when
/// its caps list none.
fn offered_categories(capabilities: &Capabilities, kinds: &[Kind]) -> String {
    let offered: Vec<u32> = capabilities.categories.iter().map(|c| c.id).collect();
    let mut categories: Vec<String> = Vec::new();
    for kind in kinds {
        for id in standard_categories(*kind) {
            let text = id.to_string();
            if (offered.is_empty() || offered.contains(id)) && !categories.contains(&text) {
                categories.push(text);
            }
        }
    }
    categories.join(",")
}

/// The standard categories for a Kind. An indexer manager maps them onto each
/// tracker's own, so the Indexer config does not list them.
fn standard_categories(kind: Kind) -> &'static [u32] {
    match kind {
        Kind::Film => &[2000],
        Kind::Show | Kind::DailyShow => &[5000],
        Kind::Anime => &[5070],
    }
}

/// The query parameters for one search, without paging. Ids replace the name when the
/// mode takes them: a name spelled differently from the tracker's then still matches.
fn search_params(capabilities: &Capabilities, query: &SearchQuery) -> Vec<(&'static str, String)> {
    let (mode, mode_params) = match query.kind {
        Kind::Film => ("movie", &capabilities.movie_search),
        Kind::Show | Kind::DailyShow | Kind::Anime => ("tvsearch", &capabilities.tv_search),
    };
    let (mode, supported) = match mode_params {
        Some(supported) => (mode, supported.as_slice()),
        None => ("search", capabilities.search.as_deref().unwrap_or_default()),
    };
    let supports = |param: &str| supported.iter().any(|p| p == param);

    let mut ids = Vec::new();
    let imdb = query.ids.imdb_id.as_deref().and_then(imdb_id);
    if supports("imdbid")
        && let Some(imdb) = imdb
    {
        // The bare number: the search spec has no `tt`, and Indexers accept both.
        ids.push(("imdbid", imdb.trim_start_matches("tt").to_owned()));
    }
    if supports("tmdbid")
        && let Some(tmdb) = query.ids.tmdb_id
    {
        ids.push(("tmdbid", tmdb.to_string()));
    }
    if supports("tvdbid")
        && let Some(tvdb) = query.ids.tvdb_id
    {
        ids.push(("tvdbid", tvdb.to_string()));
    }
    // Anime releases are named `Name - 03`, which `season` and `ep` do not find.
    let numbered = query.absolute.is_none() && supports("season") && supports("ep");
    // Without `season` and `ep` the name must say which Part: ids alone find every episode.
    let in_name = match query.absolute {
        Some(absolute) => Some(format!("{absolute:02}")),
        None if numbered => None,
        None => part_in_name(query),
    };

    let mut params = vec![("t", mode.to_owned())];
    if ids.is_empty() || in_name.is_some() {
        let mut q = query.name.clone();
        // A show's year is its first season's, so it would narrow out later seasons.
        if query.kind == Kind::Film
            && let Some(year) = query.year
        {
            if supports("year") {
                params.push(("year", year.to_string()));
            } else {
                q = format!("{q} {year}");
            }
        }
        if let Some(part) = in_name {
            q = format!("{q} {part}");
        }
        params.push(("q", q));
    } else {
        params.extend(ids);
    }
    if numbered {
        let (season, ep) = part_params(query);
        params.extend(season.map(|season| ("season", season)));
        params.extend(ep.map(|ep| ("ep", ep)));
    }

    let categories = offered_categories(capabilities, &[query.kind]);
    if !categories.is_empty() {
        params.push(("cat", categories));
    }
    params
}

/// `season` and `ep`. A daily show's are the air date's year and `MM/DD`.
fn part_params(query: &SearchQuery) -> (Option<String>, Option<String>) {
    if let Some((year, month, day)) = query.air_date.as_deref().and_then(air_date) {
        return (Some(year.to_owned()), Some(format!("{month}/{day}")));
    }
    (
        query.season.map(|season| season.to_string()),
        query.number.map(|number| number.to_string()),
    )
}

/// How a release name writes the Part: `S01E02`, `S01` alone, or `2024 03 05`.
fn part_in_name(query: &SearchQuery) -> Option<String> {
    if let Some((year, month, day)) = query.air_date.as_deref().and_then(air_date) {
        return Some(format!("{year} {month} {day}"));
    }
    let season = query.season?;
    Some(match query.number {
        Some(number) => format!("S{season:02}E{number:02}"),
        None => format!("S{season:02}"),
    })
}

fn air_date(date: &str) -> Option<(&str, &str, &str)> {
    let mut fields = date.splitn(3, '-');
    Some((fields.next()?, fields.next()?, fields.next()?))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex};

    use axum::Router;
    use axum::extract::Query;
    use axum::routing::get;
    use bowerbird_core::ExternalIds;
    use bowerbird_http::HttpSettings;

    use super::*;
    use crate::indexer::Protocol;

    fn query(kind: Kind, name: &str, year: Option<u16>, ids: ExternalIds) -> SearchQuery {
        SearchQuery {
            kind,
            name: name.to_owned(),
            year,
            ids,
            season: None,
            number: None,
            air_date: None,
            absolute: None,
        }
    }

    fn episode(kind: Kind, ids: ExternalIds, season: u32, number: u32) -> SearchQuery {
        SearchQuery {
            season: Some(season),
            number: Some(number),
            ..query(kind, "Severance", Some(2022), ids)
        }
    }

    fn severance_ids() -> ExternalIds {
        ExternalIds {
            tmdb_id: Some(95_396),
            imdb_id: Some("tt99112807".to_owned()),
            tvdb_id: Some(371_980),
        }
    }

    fn matrix_ids() -> ExternalIds {
        ExternalIds {
            tmdb_id: Some(603),
            imdb_id: Some("tt0133093".to_owned()),
            tvdb_id: None,
        }
    }

    fn params(list: &[(&'static str, &str)]) -> Vec<(&'static str, String)> {
        list.iter()
            .map(|(key, value)| (*key, (*value).to_owned()))
            .collect()
    }

    #[test]
    fn search_params_by_capability() {
        let prowlarr = parse_capabilities(include_str!("../fixtures/prowlarr_caps.xml")).unwrap();
        let name_only = Capabilities {
            search: Some(vec!["q".to_owned()]),
            ..Capabilities::default()
        };
        let with_year = Capabilities {
            movie_search: Some(vec!["q".to_owned(), "year".to_owned()]),
            ..Capabilities::default()
        };
        let cases = [
            (
                "film by ids",
                &prowlarr,
                query(Kind::Film, "The Matrix", Some(1999), matrix_ids()),
                params(&[
                    ("t", "movie"),
                    ("imdbid", "0133093"),
                    ("tmdbid", "603"),
                    ("cat", "2000"),
                ]),
            ),
            (
                "film without ids: name and year",
                &prowlarr,
                query(Kind::Film, "The Matrix", Some(1999), ExternalIds::default()),
                params(&[("t", "movie"), ("q", "The Matrix 1999"), ("cat", "2000")]),
            ),
            (
                "year as its own parameter",
                &with_year,
                query(Kind::Film, "The Matrix", Some(1999), ExternalIds::default()),
                params(&[
                    ("t", "movie"),
                    ("year", "1999"),
                    ("q", "The Matrix"),
                    ("cat", "2000"),
                ]),
            ),
            (
                "no movie search: plain search by name",
                &name_only,
                query(Kind::Film, "The Matrix", None, matrix_ids()),
                params(&[("t", "search"), ("q", "The Matrix"), ("cat", "2000")]),
            ),
            (
                "anime: tv search, no year in the name",
                &prowlarr,
                query(Kind::Anime, "Frieren", Some(2023), ExternalIds::default()),
                params(&[("t", "tvsearch"), ("q", "Frieren"), ("cat", "5070")]),
            ),
            (
                "episode by ids, season and ep",
                &prowlarr,
                episode(Kind::Show, severance_ids(), 2, 5),
                params(&[
                    ("t", "tvsearch"),
                    ("imdbid", "11280740"),
                    ("tmdbid", "95396"),
                    ("tvdbid", "371980"),
                    ("season", "2"),
                    ("ep", "5"),
                    ("cat", "5000"),
                ]),
            ),
            (
                "episode without ids: name, no year",
                &prowlarr,
                episode(Kind::Show, ExternalIds::default(), 2, 5),
                params(&[
                    ("t", "tvsearch"),
                    ("q", "Severance"),
                    ("season", "2"),
                    ("ep", "5"),
                    ("cat", "5000"),
                ]),
            ),
            (
                "no tv search: the episode in the name, ids dropped",
                &name_only,
                episode(Kind::Show, severance_ids(), 2, 5),
                params(&[("t", "search"), ("q", "Severance S02E05"), ("cat", "5000")]),
            ),
            (
                "daily show: air date as season and ep",
                &prowlarr,
                SearchQuery {
                    air_date: Some("2024-03-05".to_owned()),
                    ..query(
                        Kind::DailyShow,
                        "The Daily Show",
                        None,
                        ExternalIds::default(),
                    )
                },
                params(&[
                    ("t", "tvsearch"),
                    ("q", "The Daily Show"),
                    ("season", "2024"),
                    ("ep", "03/05"),
                    ("cat", "5000"),
                ]),
            ),
            (
                "anime episode: absolute number in the name, ids dropped",
                &prowlarr,
                SearchQuery {
                    absolute: Some(3),
                    ..episode(Kind::Anime, severance_ids(), 1, 3)
                },
                params(&[("t", "tvsearch"), ("q", "Severance 03"), ("cat", "5070")]),
            ),
            (
                "anime episode without an absolute number: season and ep",
                &prowlarr,
                episode(Kind::Anime, ExternalIds::default(), 0, 1),
                params(&[
                    ("t", "tvsearch"),
                    ("q", "Severance"),
                    ("season", "0"),
                    ("ep", "1"),
                    ("cat", "5070"),
                ]),
            ),
        ];
        for (case, capabilities, query, expected) in cases {
            assert_eq!(search_params(capabilities, &query), expected, "{case}");
        }
    }

    #[test]
    fn categories_the_indexer_lacks_are_left_out() {
        let capabilities = Capabilities {
            search: Some(vec!["q".to_owned()]),
            categories: vec![crate::Category {
                id: 2000,
                name: "Movies".to_owned(),
            }],
            ..Capabilities::default()
        };
        let query = query(Kind::Show, "Severance", None, ExternalIds::default());
        let params = search_params(&capabilities, &query);
        assert!(params.iter().all(|(key, _)| *key != "cat"), "{params:?}");
    }

    #[test]
    fn api_url_keeps_the_base_path() {
        let http = HttpClient::new(&HttpSettings::default()).unwrap();
        for (url, expected) in [
            ("http://prowlarr:9696/1/", "http://prowlarr:9696/1/api"),
            ("http://prowlarr:9696/1", "http://prowlarr:9696/1/api"),
            ("http://jackett:9117/", "http://jackett:9117/api"),
        ] {
            let indexer = Indexer {
                protocol: Protocol::Torznab,
                url: url.to_owned(),
                script: None,
                access: BTreeMap::new(),
                api_key: None,
                categories: BTreeMap::new(),
                max_pages: 1,
                rate_limit: None,
                feed: true,
                feed_interval_minutes: None,
                priority: None,
            };
            let torznab = Torznab::new(IndexerId::new("x"), indexer, http.clone(), None).unwrap();
            assert_eq!(torznab.api_url.as_str(), expected, "{url}");
        }
    }

    /// A wrong key can come back as 401 with an `<error>` body; the body wins.
    #[tokio::test]
    async fn an_error_body_beats_the_status() {
        let app = Router::new().route(
            "/api",
            get(|| async {
                (
                    axum::http::StatusCode::UNAUTHORIZED,
                    r#"<?xml version="1.0" encoding="UTF-8"?><error code="100" description="Invalid API Key"/>"#,
                )
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await });

        let http = HttpClient::new(&HttpSettings::default()).unwrap();
        let indexer = Indexer {
            protocol: Protocol::Torznab,
            url,
            script: None,
            access: BTreeMap::new(),
            api_key: None,
            categories: BTreeMap::new(),
            max_pages: 1,
            rate_limit: None,
            feed: true,
            feed_interval_minutes: None,
            priority: None,
        };
        let torznab = Torznab::new(IndexerId::new("prowlarr"), indexer, http, None).unwrap();
        let error = torznab.capabilities().await.unwrap_err();
        assert!(
            matches!(&error, TorznabError::Refused { code: 100, description } if description == "Invalid API Key"),
            "{error:?}"
        );
    }

    /// A stand-in Indexer: caps with a page of 3, then the first fixture (3 items) at
    /// offset 0 and the second (2 items) after.
    #[tokio::test]
    async fn pages_until_a_short_page() {
        let seen: Arc<Mutex<Vec<BTreeMap<String, String>>>> = Arc::default();
        let log = Arc::clone(&seen);
        let app = Router::new().route(
            "/1/api",
            get(move |Query(query): Query<BTreeMap<String, String>>| {
                log.lock().unwrap().push(query.clone());
                async move {
                    match (query["t"].as_str(), query.get("offset").map(String::as_str)) {
                        ("caps", _) => include_str!("../fixtures/prowlarr_caps.xml")
                            .replace(r#"max="100""#, r#"max="3""#),
                        (_, Some("0")) => {
                            include_str!("../fixtures/prowlarr_search.xml").to_owned()
                        }
                        _ => include_str!("../fixtures/jackett_search.xml").to_owned(),
                    }
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/1/", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await });

        let http = HttpClient::new(&HttpSettings {
            per_host_interval_ms: 0,
            ..HttpSettings::default()
        })
        .unwrap();
        let indexer = Indexer {
            protocol: Protocol::Torznab,
            url,
            script: None,
            access: BTreeMap::new(),
            api_key: None,
            categories: BTreeMap::from([(100001, 2040)]),
            max_pages: 5,
            rate_limit: None,
            feed: true,
            feed_interval_minutes: None,
            priority: None,
        };
        let torznab = Torznab::new(IndexerId::new("prowlarr"), indexer, http, None).unwrap();
        let query = query(Kind::Film, "The Matrix", Some(1999), matrix_ids());
        let releases = torznab.search(&query).await.unwrap();

        assert_eq!(releases.len(), 5, "both pages");
        assert!(
            releases.iter().all(|r| r.indexer_id.as_str() == "prowlarr"),
            "stamped with the Indexer"
        );
        assert_eq!(releases[0].categories, [2000, 2040], "remapped");
        let seen = seen.lock().unwrap();
        let requests: Vec<(&str, Option<&str>, Option<&str>)> = seen
            .iter()
            .map(|q| {
                (
                    q["t"].as_str(),
                    q.get("offset").map(String::as_str),
                    q.get("limit").map(String::as_str),
                )
            })
            .collect();
        assert_eq!(
            requests,
            [
                ("caps", None, None),
                ("movie", Some("0"), Some("3")),
                ("movie", Some("3"), Some("3")),
            ]
        );
        assert_eq!(seen[1].get("imdbid").map(String::as_str), Some("0133093"));
    }
}
