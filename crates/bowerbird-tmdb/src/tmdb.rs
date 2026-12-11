use std::time::Duration;

use bowerbird_cache::{CacheError, Caches, FileCache};
use bowerbird_core::plugin::{MetadataSource, TitleMetadata, TitleQuery};
use bowerbird_core::{ErrorKind, ExternalIds, Kind, OperationError};
use bowerbird_http::{HttpClient, HttpError};
use bowerbird_settings::Secret;
use futures::FutureExt as _;
use futures::future::BoxFuture;
use reqwest::StatusCode;
use serde::de::DeserializeOwned;
use url::Url;

use crate::response::{FindResponse, Movie, SearchResponse, SearchResult};
use crate::tmdb_settings::TmdbSettings;

/// The Metadata source for films. Cloning shares the client and the cache.
#[derive(Clone)]
pub struct Tmdb {
    http: HttpClient,
    cache: FileCache,
    url: String,
    api_key: Option<Secret>,
}

impl Tmdb {
    pub fn new(
        settings: TmdbSettings,
        http: HttpClient,
        caches: &Caches,
    ) -> Result<Self, CacheError> {
        let ttl = Duration::from_secs(settings.cache_hours.saturating_mul(3600));
        Ok(Self {
            http,
            cache: caches.file_cache("tmdb", ttl)?,
            url: settings.url.trim_end_matches('/').to_owned(),
            api_key: settings.api_key,
        })
    }

    async fn search_films(&self, query: &TitleQuery) -> Result<Vec<TitleMetadata>, OperationError> {
        if query.kind != Kind::Film {
            return Err(OperationError::new(
                ErrorKind::InvalidInput,
                format!("TMDB here knows films, not a {}", query.kind),
            ));
        }
        let mut params = vec![("query", query.name.clone())];
        if let Some(year) = query.year {
            params.push(("year", year.to_string()));
        }
        let response: SearchResponse = self.get("/search/movie", &params).await?;
        Ok(response
            .results
            .into_iter()
            .map(SearchResult::into_metadata)
            .collect())
    }

    async fn lookup_film(&self, ids: &ExternalIds) -> Result<TitleMetadata, OperationError> {
        let tmdb_id = match (ids.tmdb_id, &ids.imdb_id) {
            (Some(id), _) => id,
            (None, Some(imdb_id)) => {
                // It goes into the URL path.
                let digits = imdb_id.strip_prefix("tt").unwrap_or_default();
                if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
                    return Err(OperationError::new(
                        ErrorKind::InvalidInput,
                        format!("{imdb_id} is not an IMDb id such as tt1160419"),
                    ));
                }
                let path = format!("/find/{imdb_id}");
                let found: FindResponse = self
                    .get(&path, &[("external_source", "imdb_id".to_owned())])
                    .await?;
                let Some(movie) = found.movie_results.first() else {
                    return Err(OperationError::new(
                        ErrorKind::NotFound,
                        format!("TMDB has no film with IMDb id {imdb_id}"),
                    ));
                };
                movie.id
            }
            (None, None) => {
                return Err(OperationError::new(
                    ErrorKind::InvalidInput,
                    "no tmdb_id or imdb_id to look up",
                ));
            }
        };
        let params = [(
            "append_to_response",
            "release_dates,external_ids".to_owned(),
        )];
        let movie: Movie = self.get(&format!("/movie/{tmdb_id}"), &params).await?;
        Ok(movie.into_metadata())
    }

    /// Through the File cache: the key is the URL, so a new API key fetches afresh.
    async fn get<T: DeserializeOwned>(
        &self,
        path: &str,
        params: &[(&str, String)],
    ) -> Result<T, OperationError> {
        let Some(api_key) = &self.api_key else {
            return Err(
                OperationError::new(ErrorKind::Unavailable, "no TMDB API key is set")
                    .with_hint("set tmdb.api_key, e.g. {env: TMDB_API_KEY}"),
            );
        };
        let mut url = Url::parse(&format!("{}{path}", self.url)).map_err(|error| {
            OperationError::new(ErrorKind::Internal, format!("TMDB URL: {error}"))
                .with_hint("check tmdb.url")
        })?;
        url.query_pairs_mut()
            .extend_pairs(params)
            .append_pair("api_key", api_key.expose());
        let body = self
            .http
            .get_cached(&self.cache, url.as_str())
            .await
            .map_err(tmdb_error)?;
        serde_json::from_slice(&body).map_err(|error| {
            OperationError::new(
                ErrorKind::Unavailable,
                format!("TMDB sent an answer we cannot read: {error}"),
            )
        })
    }
}

fn tmdb_error(error: HttpError) -> OperationError {
    match &error {
        HttpError::Status { status, .. } if *status == StatusCode::NOT_FOUND => {
            OperationError::new(ErrorKind::NotFound, "TMDB has no such film")
        }
        HttpError::Status { status, .. } if *status == StatusCode::UNAUTHORIZED => {
            OperationError::from(error).with_hint("check tmdb.api_key")
        }
        _ => error.into(),
    }
}

impl MetadataSource for Tmdb {
    fn search<'a>(
        &'a self,
        query: &'a TitleQuery,
    ) -> BoxFuture<'a, Result<Vec<TitleMetadata>, OperationError>> {
        self.search_films(query).boxed()
    }

    fn lookup<'a>(
        &'a self,
        ids: &'a ExternalIds,
    ) -> BoxFuture<'a, Result<TitleMetadata, OperationError>> {
        self.lookup_film(ids).boxed()
    }
}
