use std::collections::HashSet;

use bowerbird_core::id::IndexerId;
use bowerbird_core::plugin::{IndexerProtocol, SearchQuery};
use bowerbird_core::{Kind, OperationError, Release};
use bowerbird_http::{HttpClient, HttpError};
use futures::FutureExt as _;
use futures::future::BoxFuture;
use reqwest::Method;
use tokio::sync::OnceCell;
use url::Url;

use crate::capabilities::{Capabilities, parse_capabilities};
use crate::feed::{imdb_id, parse_feed};
use crate::indexer::Indexer;
use crate::torznab_error::TorznabError;

/// The page size we ask for when the Indexer does not say.
const DEFAULT_PAGE_SIZE: u32 = 100;

/// One configured Torznab Indexer. Its capabilities are fetched once, on first use.
pub struct Torznab {
    indexer_id: IndexerId,
    indexer: Indexer,
    api_url: Url,
    http: HttpClient,
    capabilities: OnceCell<Capabilities>,
}

impl Torznab {
    pub fn new(
        indexer_id: IndexerId,
        indexer: Indexer,
        http: HttpClient,
    ) -> Result<Self, TorznabError> {
        let mut base = Url::parse(&indexer.url)?;
        // Without the slash, `join` would replace the last segment instead of adding one.
        if !base.path().ends_with('/') {
            base.set_path(&format!("{}/", base.path()));
        }
        Ok(Self {
            api_url: base.join("api")?,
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
            let found = parse_feed(&body, &self.indexer_id, &self.indexer.categories)?;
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

    async fn get(&self, params: &[(&str, String)]) -> Result<String, TorznabError> {
        let mut url = self.api_url.clone();
        {
            let mut query = url.query_pairs_mut();
            query.extend_pairs(params);
            if let Some(key) = &self.indexer.api_key {
                query.append_pair("apikey", key.expose());
            }
        }
        let response = self
            .http
            .send(self.http.request(Method::GET, url.as_str()))
            .await?;
        let status = response.status();
        let host = response.url().host_str().unwrap_or_default().to_owned();
        let body = response.text().await.map_err(HttpError::from)?;
        if status.is_success() {
            return Ok(body);
        }
        // A refusal can come with an `<error>` body; prefer that.
        let refused = crate::document::parse(&body)
            .ok()
            .and_then(|document| crate::document::refusal(&document));
        Err(refused.unwrap_or_else(|| HttpError::Status { host, status }.into()))
    }
}

impl IndexerProtocol for Torznab {
    fn search<'a>(
        &'a self,
        query: &'a SearchQuery,
    ) -> BoxFuture<'a, Result<Vec<Release>, OperationError>> {
        async move { Ok(self.releases(query).await?) }.boxed()
    }
}

/// The standard categories for a Kind. An indexer manager maps them onto each
/// tracker's own, so the Indexer config does not list them.
fn standard_categories(kind: Kind) -> &'static [u32] {
    match kind {
        Kind::Film => &[2000],
        Kind::Series | Kind::DailyShow => &[5000],
        Kind::Anime => &[5070],
    }
}

/// The query parameters for one search, without paging. Ids replace the name when the
/// mode takes them: a name spelled differently from the tracker's then still matches.
fn search_params(capabilities: &Capabilities, query: &SearchQuery) -> Vec<(&'static str, String)> {
    let (mode, mode_params) = match query.kind {
        Kind::Film => ("movie", &capabilities.movie_search),
        Kind::Series | Kind::DailyShow | Kind::Anime => ("tvsearch", &capabilities.tv_search),
    };
    let (mode, supported) = match mode_params {
        Some(supported) => (mode, supported.as_slice()),
        None => ("search", capabilities.search.as_deref().unwrap_or_default()),
    };
    let supports = |param: &str| supported.iter().any(|p| p == param);

    let mut params = vec![("t", mode.to_owned())];
    let imdb = query.ids.imdb_id.as_deref().and_then(imdb_id);
    if supports("imdbid")
        && let Some(imdb) = imdb
    {
        // The bare number: the search spec has no `tt`, and Indexers accept both.
        params.push(("imdbid", imdb.trim_start_matches("tt").to_owned()));
    }
    if supports("tmdbid")
        && let Some(tmdb) = query.ids.tmdb_id
    {
        params.push(("tmdbid", tmdb.to_string()));
    }
    if params.len() == 1 {
        let mut q = query.name.clone();
        if let Some(year) = query.year {
            if supports("year") {
                params.push(("year", year.to_string()));
            } else if query.kind == Kind::Film {
                q = format!("{q} {year}");
            }
        }
        params.push(("q", q));
    }

    let offered: Vec<u32> = capabilities.categories.iter().map(|c| c.id).collect();
    let categories: Vec<String> = standard_categories(query.kind)
        .iter()
        .filter(|id| offered.is_empty() || offered.contains(id))
        .map(u32::to_string)
        .collect();
    if !categories.is_empty() {
        params.push(("cat", categories.join(",")));
    }
    params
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

    fn query(kind: Kind, name: &str, year: Option<u16>, ids: ExternalIds) -> SearchQuery {
        SearchQuery {
            kind,
            name: name.to_owned(),
            year,
            ids,
        }
    }

    fn matrix_ids() -> ExternalIds {
        ExternalIds {
            tmdb_id: Some(603),
            imdb_id: Some("tt0133093".to_owned()),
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
        let query = query(Kind::Series, "Severance", None, ExternalIds::default());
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
                url: url.to_owned(),
                api_key: None,
                categories: BTreeMap::new(),
                max_pages: 1,
            };
            let torznab = Torznab::new(IndexerId::new("x"), indexer, http.clone()).unwrap();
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
            url,
            api_key: None,
            categories: BTreeMap::new(),
            max_pages: 1,
        };
        let torznab = Torznab::new(IndexerId::new("prowlarr"), indexer, http).unwrap();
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
            url,
            api_key: None,
            categories: BTreeMap::from([(100001, 2040)]),
            max_pages: 5,
        };
        let torznab = Torznab::new(IndexerId::new("prowlarr"), indexer, http).unwrap();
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
