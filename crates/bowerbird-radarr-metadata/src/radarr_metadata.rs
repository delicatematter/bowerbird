use std::time::Duration;

use bowerbird_cache::{CacheError, Caches, FileCache};
use bowerbird_core::plugin::{MetadataSource, MetadataSourceName, TitleMetadata, TitleQuery};
use bowerbird_core::{ErrorKind, ExternalIds, Kind, OperationError};
use bowerbird_http::{HttpClient, HttpError, RateLimitKey};
use futures::FutureExt as _;
use futures::future::BoxFuture;
use reqwest::{Method, StatusCode};
use serde::de::DeserializeOwned;
use url::Url;

use crate::radarr_metadata_settings::RadarrMetadataSettings;
use crate::response::Movie;

const KEY: RateLimitKey = RateLimitKey::Metadata(MetadataSourceName::RadarrMetadata);

/// The Metadata source for films, from Radarr's metadata service. Needs no key. Cloning
/// shares the client and the cache.
#[derive(Clone)]
pub struct RadarrMetadata {
    http: HttpClient,
    cache: FileCache,
    url: String,
}

impl RadarrMetadata {
    pub fn new(
        settings: RadarrMetadataSettings,
        http: HttpClient,
        caches: &Caches,
    ) -> Result<Self, CacheError> {
        let ttl = Duration::from_secs(settings.cache_hours.saturating_mul(3600));
        http.set_rate_limit(&KEY, Some(settings.rate_limit));
        Ok(Self {
            http,
            cache: caches.file_cache("radarr_metadata", ttl)?,
            url: settings.url.trim_end_matches('/').to_owned(),
        })
    }

    async fn search_films(&self, query: &TitleQuery) -> Result<Vec<TitleMetadata>, OperationError> {
        films_only(query.kind)?;
        let mut params = vec![("q", query.name.trim().to_lowercase())];
        if let Some(year) = query.year {
            params.push(("year", year.to_string()));
        }
        let found: Vec<Movie> = self.get("/search", &params).await?;
        Ok(found.into_iter().map(Movie::into_metadata).collect())
    }

    async fn lookup_film(
        &self,
        kind: Kind,
        ids: &ExternalIds,
    ) -> Result<TitleMetadata, OperationError> {
        films_only(kind)?;
        if let Some(tmdb_id) = ids.tmdb_id {
            let movie: Movie = self.get(&format!("/movie/{tmdb_id}"), &[]).await?;
            return Ok(movie.into_metadata());
        }
        let Some(imdb_id) = &ids.imdb_id else {
            return Err(OperationError::new(
                ErrorKind::InvalidInput,
                "no tmdb_id or imdb_id to look up",
            ));
        };
        // It goes into the URL path, so only `tt` and digits pass.
        let digits = imdb_id.strip_prefix("tt").unwrap_or_default();
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return Err(OperationError::new(
                ErrorKind::InvalidInput,
                format!("{imdb_id} is not an IMDb id such as tt1160419"),
            ));
        }
        let found: Vec<Movie> = self.get(&format!("/movie/imdb/{imdb_id}"), &[]).await?;
        found
            .into_iter()
            .next()
            .map(Movie::into_metadata)
            .ok_or_else(|| {
                OperationError::new(
                    ErrorKind::NotFound,
                    format!("Radarr's metadata service has no film {imdb_id}"),
                )
            })
    }

    /// Through the File cache, keyed by the URL: the service takes no key.
    async fn get<T: DeserializeOwned>(
        &self,
        path: &str,
        params: &[(&str, String)],
    ) -> Result<T, OperationError> {
        let mut url = Url::parse(&format!("{}{path}", self.url)).map_err(|error| {
            OperationError::new(ErrorKind::Internal, format!("Radarr metadata URL: {error}"))
                .with_hint("check radarr_metadata.url")
        })?;
        if !params.is_empty() {
            url.query_pairs_mut().extend_pairs(params);
        }
        let request = self.http.request(Method::GET, url.as_str());
        let body = self
            .http
            .get_cached(&self.cache, url.as_str(), &KEY, request)
            .await
            .map_err(service_error)?;
        serde_json::from_slice(&body).map_err(|error| {
            OperationError::new(
                ErrorKind::Unavailable,
                format!("Radarr's metadata service sent an answer we cannot read: {error}"),
            )
        })
    }
}

fn films_only(kind: Kind) -> Result<(), OperationError> {
    if kind == Kind::Film {
        return Ok(());
    }
    Err(OperationError::new(
        ErrorKind::InvalidInput,
        "Radarr's metadata service knows films, not shows",
    )
    .with_hint("metadata.shows names the source for shows"))
}

fn service_error(error: HttpError) -> OperationError {
    match &error {
        HttpError::Status { status, .. } if *status == StatusCode::NOT_FOUND => {
            OperationError::new(
                ErrorKind::NotFound,
                "Radarr's metadata service has no such film",
            )
        }
        HttpError::Status { status, .. }
            if matches!(*status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) =>
        {
            OperationError::new(
                ErrorKind::Forbidden,
                format!("Radarr's metadata service refused Bowerbird ({status})"),
            )
            .with_hint("set metadata.films to tmdb while it refuses")
        }
        _ => error.into(),
    }
}

impl MetadataSource for RadarrMetadata {
    fn search<'a>(
        &'a self,
        query: &'a TitleQuery,
    ) -> BoxFuture<'a, Result<Vec<TitleMetadata>, OperationError>> {
        self.search_films(query).boxed()
    }

    fn lookup<'a>(
        &'a self,
        kind: Kind,
        ids: &'a ExternalIds,
    ) -> BoxFuture<'a, Result<TitleMetadata, OperationError>> {
        self.lookup_film(kind, ids).boxed()
    }
}
