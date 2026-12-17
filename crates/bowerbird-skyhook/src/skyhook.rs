use bowerbird_cache::{CacheError, Caches};
use bowerbird_core::plugin::{MetadataSource, MetadataSourceName, TitleMetadata, TitleQuery};
use bowerbird_core::{ErrorKind, ExternalIds, Frequency, Kind, OperationError};
use bowerbird_http::{HttpClient, MetadataClient};
use futures::FutureExt as _;
use futures::future::BoxFuture;

use crate::response::Show;
use crate::skyhook_settings::SkyhookSettings;

/// Skyhook answers in this language; its path segment.
const LANGUAGE: &str = "en";

/// The Metadata source for shows, from Sonarr's Skyhook. Needs no key.
pub struct Skyhook {
    client: MetadataClient,
}

impl Skyhook {
    pub fn new(
        settings: SkyhookSettings,
        http: HttpClient,
        caches: &Caches,
    ) -> Result<Self, CacheError> {
        Ok(Self {
            client: MetadataClient::new(
                MetadataSourceName::Skyhook,
                http,
                caches,
                &settings.url,
                settings.cache_hours,
                settings.rate_limit,
            )?,
        })
    }

    /// Skyhook takes no year; a year asked for narrows its answer here.
    async fn search_shows(&self, query: &TitleQuery) -> Result<Vec<TitleMetadata>, OperationError> {
        let found = self.search_term(&query.name).await?;
        Ok(found
            .into_iter()
            .map(|show| show.into_metadata(query.kind))
            .filter(|show| query.year.is_none_or(|year| show.year == Some(year)))
            .collect())
    }

    async fn search_term(&self, term: &str) -> Result<Vec<Show>, OperationError> {
        let term = term.trim().to_lowercase();
        self.client
            .get(&format!("/search/{LANGUAGE}/"), &[("term", term)], None)
            .await
    }

    /// TheTVDB's id at once; a TMDB or IMDb id through the `tmdb:` and `imdb:` search
    /// terms Skyhook answers, which costs one more call.
    async fn lookup_show(
        &self,
        kind: Kind,
        ids: &ExternalIds,
    ) -> Result<TitleMetadata, OperationError> {
        let tvdb_id = match ids.tvdb_id {
            Some(id) => id,
            None => self.tvdb_id(ids).await?,
        };
        let show: Show = self
            .client
            .get(&format!("/shows/{LANGUAGE}/{tvdb_id}"), &[], None)
            .await?;
        Ok(show.into_metadata(kind))
    }

    /// Skyhook reads no slug, so one search by the slug's words, kept only on an exact
    /// match: a near name is never taken for it.
    async fn tvdb_id_of_slug(&self, slug: &str) -> Result<u64, OperationError> {
        let found = self.search_term(&slug.replace('-', " ")).await?;
        (found.into_iter())
            .find(|show| show.slug.as_deref() == Some(slug))
            .map(|show| show.tvdb_id)
            .ok_or_else(|| {
                OperationError::new(
                    ErrorKind::NotFound,
                    format!("Skyhook has no show with the TheTVDB slug {slug}"),
                )
            })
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
        self.lookup_show(kind, ids).boxed()
    }

    fn tvdb_id_by_slug<'a>(&'a self, slug: &'a str) -> BoxFuture<'a, Result<u64, OperationError>> {
        self.tvdb_id_of_slug(slug).boxed()
    }

    fn requests_sent(&self) -> u64 {
        self.client.requests_sent()
    }

    fn calls_allowed(&self) -> Option<Frequency> {
        Some(self.client.calls_allowed())
    }

    fn search_lists_aliases(&self, _: Kind) -> bool {
        true
    }
}
