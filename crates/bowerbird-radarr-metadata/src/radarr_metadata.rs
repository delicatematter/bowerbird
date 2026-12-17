use bowerbird_cache::{CacheError, Caches};
use bowerbird_core::plugin::{MetadataSource, MetadataSourceName, TitleMetadata, TitleQuery};
use bowerbird_core::{ErrorKind, ExternalIds, Frequency, Kind, OperationError};
use bowerbird_http::{HttpClient, MetadataClient};
use futures::FutureExt as _;
use futures::future::BoxFuture;

use crate::radarr_metadata_settings::RadarrMetadataSettings;
use crate::response::Movie;

/// The Metadata source for films, from Radarr's metadata service. Needs no key.
pub struct RadarrMetadata {
    client: MetadataClient,
}

impl RadarrMetadata {
    pub fn new(
        settings: RadarrMetadataSettings,
        http: HttpClient,
        caches: &Caches,
    ) -> Result<Self, CacheError> {
        Ok(Self {
            client: MetadataClient::new(
                MetadataSourceName::RadarrMetadata,
                http,
                caches,
                &settings.url,
                settings.cache_hours,
                settings.rate_limit,
            )?,
        })
    }

    async fn search_films(&self, query: &TitleQuery) -> Result<Vec<TitleMetadata>, OperationError> {
        let mut params = vec![("q", query.name.trim().to_lowercase())];
        if let Some(year) = query.year {
            params.push(("year", year.to_string()));
        }
        let found: Vec<Movie> = self.client.get("/search", &params, None).await?;
        Ok(found.into_iter().map(Movie::into_metadata).collect())
    }

    async fn lookup_film(&self, ids: &ExternalIds) -> Result<TitleMetadata, OperationError> {
        if let Some(tmdb_id) = ids.tmdb_id {
            let movie: Movie = self
                .client
                .get(&format!("/movie/{tmdb_id}"), &[], None)
                .await?;
            return Ok(movie.into_metadata());
        }
        let Some(raw) = &ids.imdb_id else {
            return Err(OperationError::new(
                ErrorKind::InvalidInput,
                "no tmdb_id or imdb_id to look up",
            ));
        };
        // It goes into the URL path, so only `tt` and digits pass.
        let Some(imdb_id) = bowerbird_core::title::imdb_id(raw) else {
            return Err(OperationError::new(
                ErrorKind::InvalidInput,
                format!("{raw} is not an IMDb id such as tt1160419"),
            ));
        };
        let found: Vec<Movie> = self
            .client
            .get(&format!("/movie/imdb/{imdb_id}"), &[], None)
            .await?;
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
        _: Kind,
        ids: &'a ExternalIds,
    ) -> BoxFuture<'a, Result<TitleMetadata, OperationError>> {
        self.lookup_film(ids).boxed()
    }

    fn requests_sent(&self) -> u64 {
        self.client.requests_sent()
    }

    fn calls_allowed(&self) -> Option<Frequency> {
        Some(self.client.calls_allowed())
    }

    /// `/search` answers the same Movie as `/movie/{id}`.
    fn searches_whole(&self, _: Kind) -> bool {
        true
    }

    fn search_lists_aliases(&self, _: Kind) -> bool {
        true
    }
}
