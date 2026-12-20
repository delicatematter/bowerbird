use std::collections::HashMap;
use std::sync::Arc;

use bowerbird_core::plugin::{MetadataSource, MetadataSourceName, TitleMetadata, TitleQuery};
use bowerbird_core::{ErrorKind, ExternalIds, Frequency, Kind, OperationError};
use bowerbird_http::cache::{CacheError, Caches, FileCache};
use bowerbird_http::{HttpClient, MetadataClient, RateLimitKey, RelayAddress, SourceKey};
use bowerbird_secrets::{Plaintext, SecretUse, Secrets};
use bowerbird_settings::Live;
use futures::FutureExt as _;
use futures::future::BoxFuture;
use serde::de::DeserializeOwned;

use crate::tmdb::tmdb_settings::TmdbSettings;
use bowerbird_upstream::tmdb::{
    FindResponse, Movie, SearchResponse, SearchResult, Season, Show, ShowResult,
};

/// TMDB's API, unless a test points [`Tmdb::new`] elsewhere.
pub const API: &str = "https://api.themoviedb.org/3";

/// TMDB answers at most this many `append_to_response` items in one request.
const APPEND_LIMIT: usize = 20;

/// The Metadata source for films and shows.
pub struct Tmdb {
    client: MetadataClient,
    image_url: String,
    /// Where the key is read; `None` through a relay, which holds the key.
    own: Option<(Live<TmdbSettings>, Secrets)>,
}

const NO_KEY_HINT: &str = "settings_save a Secret holding the key in `secrets` and name it \
    in `tmdb.api_key`, or set `metadata.films` and `metadata.shows` to `relay`, which needs no \
    key";

impl Tmdb {
    /// Applies `tmdb.rate_limit` now and, under a runtime, after every save that changes it.
    pub fn new(
        settings: Live<TmdbSettings>,
        url: &str,
        http: HttpClient,
        caches: &Caches,
        secrets: Secrets,
    ) -> Result<Self, CacheError> {
        let now = settings.get();
        let client = MetadataClient::new(
            MetadataSourceName::Tmdb,
            http.clone(),
            caches,
            url,
            now.cache_hours,
            now.rate_limit,
        )?;
        // `app` also runs in plain tests, outside any runtime.
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(follow_rate_limit(settings.clone(), http));
        }
        Ok(Self {
            client,
            image_url: now.image_url.trim_end_matches('/').to_owned(),
            own: Some((settings, secrets)),
        })
    }

    /// TMDB through the relay at `address`, with no key. Posters stay on TMDB's image host.
    pub fn relayed(cache: FileCache, address: Arc<RelayAddress>) -> Self {
        Self {
            client: MetadataClient::relayed(cache, address, Some(MetadataSourceName::Tmdb)),
            image_url: TmdbSettings::default().image_url,
            own: None,
        }
    }

    async fn search_titles(
        &self,
        query: &TitleQuery,
    ) -> Result<Vec<TitleMetadata>, OperationError> {
        let mut params = vec![("query", query.name.clone())];
        if !query.kind.is_show() {
            if let Some(year) = query.year {
                params.push(("year", year.to_string()));
            }
            let response: SearchResponse<SearchResult> = self.get("/search/movie", &params).await?;
            return Ok(response
                .results
                .into_iter()
                .map(SearchResult::into_metadata)
                .collect());
        }
        if let Some(year) = query.year {
            params.push(("first_air_date_year", year.to_string()));
        }
        let response: SearchResponse<ShowResult> = self.get("/search/tv", &params).await?;
        Ok(response
            .results
            .into_iter()
            .map(|show| show.into_metadata(query.kind))
            .collect())
    }

    async fn lookup_title(
        &self,
        kind: Kind,
        ids: &ExternalIds,
    ) -> Result<TitleMetadata, OperationError> {
        let tmdb_id = match ids.tmdb_id {
            Some(id) => id,
            None => self.find(kind, ids).await?,
        };
        if kind.is_show() {
            return self.show(kind, tmdb_id).await;
        }
        let params = [(
            "append_to_response",
            "release_dates,external_ids,alternative_titles,keywords,translations".to_owned(),
        )];
        let movie: Movie = self.get(&format!("/movie/{tmdb_id}"), &params).await?;
        Ok(movie.into_metadata())
    }

    /// The show with every season's episodes: one request for the season list, then one
    /// per [`APPEND_LIMIT`] seasons rather than one per season.
    async fn show(&self, kind: Kind, tmdb_id: u64) -> Result<TitleMetadata, OperationError> {
        let path = format!("/tv/{tmdb_id}");
        let show: Show = self
            .get(
                &path,
                &[(
                    "append_to_response",
                    "external_ids,alternative_titles,keywords,translations".to_owned(),
                )],
            )
            .await?;
        let numbers: Vec<u32> = show.seasons.iter().map(|s| s.season_number).collect();
        let mut seasons = Vec::with_capacity(numbers.len());
        for chunk in numbers.chunks(APPEND_LIMIT) {
            let keys: Vec<String> = chunk.iter().map(|n| format!("season/{n}")).collect();
            let mut appended: HashMap<String, serde_json::Value> = self
                .get(&path, &[("append_to_response", keys.join(","))])
                .await?;
            for key in keys {
                // A season TMDB lists but cannot serve is left out, not the whole show.
                let Some(season) = appended.remove(&key) else {
                    continue;
                };
                let season = serde_json::from_value::<Season>(season)
                    .map_err(|error| self.client.unreadable(error))?;
                seasons.push(season);
            }
        }
        Ok(show.into_metadata(kind, seasons))
    }

    /// The TMDB id for an IMDb or TVDB id.
    async fn find(&self, kind: Kind, ids: &ExternalIds) -> Result<u64, OperationError> {
        // Either goes into the URL path, so only digits pass.
        let (id, source) = match (&ids.imdb_id, ids.tvdb_id) {
            (Some(raw), _) => match bowerbird_core::title::imdb_id(raw) {
                Some(imdb_id) => (imdb_id, "imdb_id"),
                None => {
                    return Err(OperationError::new(
                        ErrorKind::InvalidInput,
                        format!("{raw} is not an IMDb id such as tt1160419"),
                    ));
                }
            },
            (None, Some(tvdb_id)) => (tvdb_id.to_string(), "tvdb_id"),
            (None, None) => {
                return Err(OperationError::new(
                    ErrorKind::InvalidInput,
                    "no tmdb_id, imdb_id or tvdb_id to look up",
                ));
            }
        };
        let found: FindResponse = self
            .get(
                &format!("/find/{id}"),
                &[("external_source", source.to_owned())],
            )
            .await?;
        let first = if kind.is_show() {
            found.tv_results.first().map(|show| show.id)
        } else {
            found.movie_results.first().map(|movie| movie.id)
        };
        first.ok_or_else(|| {
            OperationError::new(
                ErrorKind::NotFound,
                format!("TMDB has no {kind} with {source} {id}"),
            )
        })
    }

    /// `None` through a relay.
    fn api_key(&self) -> Result<Option<Plaintext>, OperationError> {
        let Some((settings, secrets)) = &self.own else {
            return Ok(None);
        };
        let settings = settings.get();
        let Some(name) = &settings.api_key else {
            return Err(
                OperationError::new(ErrorKind::Unavailable, "no TMDB API key is set")
                    .with_hint(NO_KEY_HINT),
            );
        };
        let key = secrets.get(name, SecretUse::part("tmdb")).ok_or_else(|| {
            OperationError::new(ErrorKind::Unavailable, format!("Secret {name} is not set"))
                .with_hint(format!("settings_save sets it in `secrets` as {name}"))
        })?;
        Ok(Some(key))
    }

    /// TMDB's poster path, on TMDB's image host.
    fn full_poster_url(&self, title: &mut TitleMetadata) {
        if let Some(path) = title.poster.take() {
            title.poster = Some(format!("{}{path}", self.image_url));
        }
    }

    async fn get<T: DeserializeOwned>(
        &self,
        path: &str,
        params: &[(&str, String)],
    ) -> Result<T, OperationError> {
        let api_key = self.api_key()?;
        let credential = api_key.as_ref().map(|key| {
            let key = key.expose();
            if is_read_access_token(key) {
                SourceKey::Bearer(key)
            } else {
                SourceKey::Query("api_key", key)
            }
        });
        self.client.get(path, params, credential).await
    }
}

/// A call already waiting keeps its turn; the calls made, today's included, still count.
async fn follow_rate_limit(mut settings: Live<TmdbSettings>, http: HttpClient) {
    let key = RateLimitKey::Metadata(MetadataSourceName::Tmdb);
    while settings.changed().await {
        http.set_rate_limit(&key, Some(settings.get().rate_limit));
    }
}

/// TMDB's account page offers a v4 read access token, a JWT sent as a Bearer header,
/// beside the v3 key (32 hex characters) sent as `api_key`. Anything not JWT-shaped
/// goes as a v3 key.
fn is_read_access_token(key: &str) -> bool {
    let parts: Vec<&str> = key.split('.').collect();
    parts.len() == 3
        && parts.iter().all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        })
}

impl MetadataSource for Tmdb {
    fn search<'a>(
        &'a self,
        query: &'a TitleQuery,
    ) -> BoxFuture<'a, Result<Vec<TitleMetadata>, OperationError>> {
        async move {
            let mut found = self.search_titles(query).await?;
            for title in &mut found {
                self.full_poster_url(title);
            }
            Ok(found)
        }
        .boxed()
    }

    fn lookup<'a>(
        &'a self,
        kind: Kind,
        ids: &'a ExternalIds,
    ) -> BoxFuture<'a, Result<TitleMetadata, OperationError>> {
        async move {
            let mut title = self.lookup_title(kind, ids).await?;
            self.full_poster_url(&mut title);
            Ok(title)
        }
        .boxed()
    }

    fn requests_sent(&self) -> u64 {
        self.client.requests_sent()
    }

    fn unusable(&self) -> Option<OperationError> {
        self.api_key().err()
    }

    fn calls_allowed(&self) -> Option<Frequency> {
        Some(self.client.calls_allowed())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_jwt_is_a_read_access_token_and_anything_else_a_v3_key() {
        let cases = [
            (
                "eyJhbGciOiJIUzI1NiJ9.eyJhdWQiOiIxMjMifQ.c2lnbmF0dXJl_-x",
                true,
            ),
            ("0123456789abcdef0123456789abcdef", false),
            ("k3y", false),
            ("a.b", false),
            ("a..c", false),
            ("a.b.c.d", false),
            ("eyJ.e30=.sig", false),
        ];
        for (key, expected) in cases {
            assert_eq!(is_read_access_token(key), expected, "{key}");
        }
    }
}
