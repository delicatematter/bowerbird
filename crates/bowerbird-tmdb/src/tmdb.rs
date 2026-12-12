use std::collections::HashMap;
use std::time::Duration;

use bowerbird_cache::{CacheError, Caches, FileCache};
use bowerbird_core::plugin::{MetadataSource, MetadataSourceName, TitleMetadata, TitleQuery};
use bowerbird_core::{ErrorKind, ExternalIds, Kind, OperationError};
use bowerbird_http::{HttpClient, HttpError, RateLimitKey};
use bowerbird_settings::Secret;
use futures::FutureExt as _;
use futures::future::BoxFuture;
use reqwest::{Method, StatusCode};
use serde::de::DeserializeOwned;
use url::Url;

use crate::response::{
    FindResponse, Movie, SearchResponse, SearchResult, Season, Show, ShowResult,
};
use crate::tmdb_settings::TmdbSettings;

const KEY: RateLimitKey = RateLimitKey::Metadata(MetadataSourceName::Tmdb);

/// TMDB answers at most this many `append_to_response` items in one request.
const APPEND_LIMIT: usize = 20;

/// The Metadata source for films and shows. Cloning shares the client and the cache.
#[derive(Clone)]
pub struct Tmdb {
    http: HttpClient,
    cache: FileCache,
    url: String,
    image_url: String,
    api_key: Option<Secret>,
}

impl Tmdb {
    pub fn new(
        settings: TmdbSettings,
        http: HttpClient,
        caches: &Caches,
    ) -> Result<Self, CacheError> {
        let ttl = Duration::from_secs(settings.cache_hours.saturating_mul(3600));
        http.set_rate_limit(&KEY, Some(settings.rate_limit));
        Ok(Self {
            http,
            cache: caches.file_cache("tmdb", ttl)?,
            url: settings.url.trim_end_matches('/').to_owned(),
            image_url: settings.image_url.trim_end_matches('/').to_owned(),
            api_key: settings.api_key,
        })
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
            "release_dates,external_ids,alternative_titles,keywords".to_owned(),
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
                    "external_ids,alternative_titles,keywords".to_owned(),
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
                seasons.push(serde_json::from_value::<Season>(season).map_err(unreadable)?);
            }
        }
        Ok(show.into_metadata(kind, seasons))
    }

    /// The TMDB id for an IMDb or TVDB id.
    async fn find(&self, kind: Kind, ids: &ExternalIds) -> Result<u64, OperationError> {
        // Either goes into the URL path, so only digits pass.
        let (id, source) = match (&ids.imdb_id, ids.tvdb_id) {
            (Some(imdb_id), _) => {
                let digits = imdb_id.strip_prefix("tt").unwrap_or_default();
                if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
                    return Err(OperationError::new(
                        ErrorKind::InvalidInput,
                        format!("{imdb_id} is not an IMDb id such as tt1160419"),
                    ));
                }
                (imdb_id.clone(), "imdb_id")
            }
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

    /// TMDB's poster path, on the host `tmdb.image_url` names.
    fn full_poster_url(&self, title: &mut TitleMetadata) {
        if let Some(path) = title.poster.take() {
            title.poster = Some(format!("{}{path}", self.image_url));
        }
    }

    /// Through the File cache, keyed by the URL without the credential.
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
        url.query_pairs_mut().extend_pairs(params);
        let cache_key = url.to_string();
        let key = api_key.expose();
        let request = if is_read_access_token(key) {
            self.http
                .request(Method::GET, url.as_str())
                .bearer_auth(key)
        } else {
            url.query_pairs_mut().append_pair("api_key", key);
            self.http.request(Method::GET, url.as_str())
        };
        let body = self
            .http
            .get_cached(&self.cache, &cache_key, &KEY, request)
            .await
            .map_err(tmdb_error)?;
        serde_json::from_slice(&body).map_err(unreadable)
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

fn unreadable(error: serde_json::Error) -> OperationError {
    OperationError::new(
        ErrorKind::Unavailable,
        format!("TMDB sent an answer we cannot read: {error}"),
    )
}

fn tmdb_error(error: HttpError) -> OperationError {
    match &error {
        HttpError::Status { status, .. } if *status == StatusCode::NOT_FOUND => {
            OperationError::new(ErrorKind::NotFound, "TMDB has no such Title")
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
