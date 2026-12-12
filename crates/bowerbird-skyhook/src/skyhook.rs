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

use crate::response::Show;
use crate::skyhook_settings::SkyhookSettings;

const KEY: RateLimitKey = RateLimitKey::Metadata(MetadataSourceName::Skyhook);

/// Skyhook answers in this language; its path segment.
const LANGUAGE: &str = "en";

/// The Metadata source for shows, from Sonarr's Skyhook. Needs no key. Cloning shares the
/// client and the cache.
#[derive(Clone)]
pub struct Skyhook {
    http: HttpClient,
    cache: FileCache,
    url: String,
}

impl Skyhook {
    pub fn new(
        settings: SkyhookSettings,
        http: HttpClient,
        caches: &Caches,
    ) -> Result<Self, CacheError> {
        let ttl = Duration::from_secs(settings.cache_hours.saturating_mul(3600));
        http.set_rate_limit(&KEY, Some(settings.rate_limit));
        Ok(Self {
            http,
            cache: caches.file_cache("skyhook", ttl)?,
            url: settings.url.trim_end_matches('/').to_owned(),
        })
    }

    /// Skyhook takes no year; a year asked for narrows its answer here.
    async fn search_shows(&self, query: &TitleQuery) -> Result<Vec<TitleMetadata>, OperationError> {
        shows_only(query.kind)?;
        let found = self.search_term(&query.name).await?;
        Ok(found
            .into_iter()
            .map(|show| show.into_metadata(query.kind))
            .filter(|show| query.year.is_none_or(|year| show.year == Some(year)))
            .collect())
    }

    async fn search_term(&self, term: &str) -> Result<Vec<Show>, OperationError> {
        let term = term.trim().to_lowercase();
        self.get(&format!("/search/{LANGUAGE}/"), &[("term", term)])
            .await
    }

    /// TheTVDB's id at once; a TMDB or IMDb id through the `tmdb:` and `imdb:` search
    /// terms Skyhook answers, which costs one more call.
    async fn lookup_show(
        &self,
        kind: Kind,
        ids: &ExternalIds,
    ) -> Result<TitleMetadata, OperationError> {
        shows_only(kind)?;
        let tvdb_id = match ids.tvdb_id {
            Some(id) => id,
            None => self.tvdb_id(ids).await?,
        };
        let show: Show = self
            .get(&format!("/shows/{LANGUAGE}/{tvdb_id}"), &[])
            .await?;
        Ok(show.into_metadata(kind))
    }

    async fn tvdb_id(&self, ids: &ExternalIds) -> Result<u64, OperationError> {
        let term = match (ids.tmdb_id, &ids.imdb_id) {
            (Some(tmdb_id), _) => format!("tmdb:{tmdb_id}"),
            (None, Some(imdb_id)) => format!("imdb:{imdb_id}"),
            (None, None) => {
                return Err(OperationError::new(
                    ErrorKind::InvalidInput,
                    "no tvdb_id, tmdb_id or imdb_id to look up",
                ));
            }
        };
        let found = self.search_term(&term).await?;
        found.first().map(|show| show.tvdb_id).ok_or_else(|| {
            OperationError::new(ErrorKind::NotFound, format!("Skyhook has no show {term}"))
        })
    }

    /// Through the File cache, keyed by the URL: Skyhook takes no key.
    async fn get<T: DeserializeOwned>(
        &self,
        path: &str,
        params: &[(&str, String)],
    ) -> Result<T, OperationError> {
        let mut url = Url::parse(&format!("{}{path}", self.url)).map_err(|error| {
            OperationError::new(ErrorKind::Internal, format!("Skyhook URL: {error}"))
                .with_hint("check skyhook.url")
        })?;
        if !params.is_empty() {
            url.query_pairs_mut().extend_pairs(params);
        }
        let request = self.http.request(Method::GET, url.as_str());
        let body = self
            .http
            .get_cached(&self.cache, url.as_str(), &KEY, request)
            .await
            .map_err(skyhook_error)?;
        serde_json::from_slice(&body).map_err(|error| {
            OperationError::new(
                ErrorKind::Unavailable,
                format!("Skyhook sent an answer we cannot read: {error}"),
            )
        })
    }
}

fn shows_only(kind: Kind) -> Result<(), OperationError> {
    if kind.is_show() {
        return Ok(());
    }
    Err(
        OperationError::new(ErrorKind::InvalidInput, "Skyhook knows shows, not films")
            .with_hint("metadata.films names the source for films"),
    )
}

fn skyhook_error(error: HttpError) -> OperationError {
    match &error {
        HttpError::Status { status, .. } if *status == StatusCode::NOT_FOUND => {
            OperationError::new(ErrorKind::NotFound, "Skyhook has no such show")
        }
        HttpError::Status { status, .. }
            if matches!(*status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) =>
        {
            OperationError::new(
                ErrorKind::Forbidden,
                format!("Skyhook refused Bowerbird ({status})"),
            )
            .with_hint("set metadata.shows to tmdb while Skyhook refuses")
        }
        _ => error.into(),
    }
}

impl MetadataSource for Skyhook {
    fn search<'a>(
        &'a self,
        query: &'a TitleQuery,
    ) -> BoxFuture<'a, Result<Vec<TitleMetadata>, OperationError>> {
        self.search_shows(query).boxed()
    }

    fn lookup<'a>(
        &'a self,
        kind: Kind,
        ids: &'a ExternalIds,
    ) -> BoxFuture<'a, Result<TitleMetadata, OperationError>> {
        async move { self.lookup_show(kind, ids).await }.boxed()
    }
}
