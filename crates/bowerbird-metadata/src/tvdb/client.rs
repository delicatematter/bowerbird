use bowerbird_core::plugin::{MetadataSource, MetadataSourceName, TitleMetadata, TitleQuery};
use bowerbird_core::{ErrorKind, ExternalIds, Frequency, Kind, OperationError};
use bowerbird_http::cache::{CacheError, Caches, FileCache};
use bowerbird_http::{HttpClient, MetadataClient, RelayAddress, SourceKey};
use bowerbird_secrets::{Plaintext, SecretUse, Secrets};
use bowerbird_settings::Live;
use futures::FutureExt as _;
use futures::future::BoxFuture;
use serde::de::DeserializeOwned;
use serde_json::json;
use std::sync::Arc;
use tokio::sync::Mutex;

use crate::tvdb::tvdb_settings::TvdbSettings;
use bowerbird_upstream::tvdb::{
    Answer, ByRemoteId, ENGLISH, Episode, EpisodePage, SearchResult, Series, SeriesId, SignedIn,
    season_type,
};

/// TheTVDB's API v4, unless a test points [`Tvdb::new`] elsewhere.
pub const API: &str = "https://api4.thetvdb.com/v4";

/// Pages of one order read at most: TheTVDB serves 500 episodes a page, and the longest
/// shows have a few thousand.
const MAX_PAGES: u32 = 40;

/// The Metadata source for shows, from TheTVDB with the user's key.
pub struct Tvdb {
    client: MetadataClient,
    /// Where the key and PIN are read; `None` through a relay, which signs in itself.
    own: Option<(Live<TvdbSettings>, Secrets)>,
    /// The bearer token of the last sign-in, with what it was made from. Held across the
    /// sign-in, so calls at once sign in once.
    token: Mutex<Option<Token>>,
}

#[derive(Clone, PartialEq, Eq)]
struct Credentials {
    key: Plaintext,
    pin: Option<Plaintext>,
}

struct Token {
    value: Plaintext,
    made_from: Credentials,
}

impl Tvdb {
    pub fn new(
        settings: Live<TvdbSettings>,
        url: &str,
        http: HttpClient,
        caches: &Caches,
        secrets: Secrets,
    ) -> Result<Self, CacheError> {
        let now = settings.get();
        let client = MetadataClient::new(
            MetadataSourceName::Tvdb,
            http,
            caches,
            url,
            now.cache_hours,
            now.rate_limit,
        )?;
        Ok(Self {
            client,
            own: Some((settings, secrets)),
            token: Mutex::new(None),
        })
    }

    /// TheTVDB through the relay at `address`, with no key and no sign-in.
    pub fn relayed(cache: FileCache, address: Arc<RelayAddress>) -> Self {
        Self {
            client: MetadataClient::relayed(cache, address, Some(MetadataSourceName::Tvdb)),
            own: None,
            token: Mutex::new(None),
        }
    }

    async fn search_shows(&self, query: &TitleQuery) -> Result<Vec<TitleMetadata>, OperationError> {
        let mut params = vec![
            ("query", query.name.trim().to_owned()),
            ("type", "series".to_owned()),
        ];
        if let Some(year) = query.year {
            params.push(("year", year.to_string()));
        }
        // An empty search may answer `null`.
        let found: Answer<Option<Vec<SearchResult>>> = self.get("/search", &params).await?;
        Ok(found
            .data
            .unwrap_or_default()
            .into_iter()
            .filter_map(|show| show.into_metadata(query.kind))
            .collect())
    }

    /// TheTVDB's id at once; a TMDB or IMDb id through TheTVDB's search by outside id,
    /// which costs one more call.
    async fn lookup_show(
        &self,
        kind: Kind,
        ids: &ExternalIds,
    ) -> Result<TitleMetadata, OperationError> {
        let tvdb_id = match ids.tvdb_id {
            Some(id) => id,
            None => self.tvdb_id(ids).await?,
        };
        let series: Answer<Series> = self
            .get(
                &format!("/series/{tvdb_id}/extended"),
                &[
                    ("meta", "translations".to_owned()),
                    ("short", "true".to_owned()),
                ],
            )
            .await?;
        let series = series.data;
        let aired = self
            .episodes(&format!("/series/{tvdb_id}/episodes/official/{ENGLISH}"))
            .await?;
        let mut orders = Vec::new();
        for order in series.orders() {
            let path = format!("/series/{tvdb_id}/episodes/{}", season_type(order));
            orders.push((order, self.episodes(&path).await?));
        }
        Ok(series.into_metadata(kind, aired, orders))
    }

    /// Every page of one order's episodes.
    async fn episodes(&self, path: &str) -> Result<Vec<Episode>, OperationError> {
        let mut episodes = Vec::new();
        for page in 0..MAX_PAGES {
            let answer: Answer<EpisodePage> = self.get(path, &[("page", page.to_string())]).await?;
            let more = answer.has_next();
            episodes.extend(answer.data.episodes);
            if !more {
                return Ok(episodes);
            }
        }
        Err(OperationError::new(
            ErrorKind::Unavailable,
            format!("TheTVDB lists more than {MAX_PAGES} pages at {path}"),
        ))
    }

    async fn tvdb_id(&self, ids: &ExternalIds) -> Result<u64, OperationError> {
        // A bare TMDB number matches that number from any outside source TheTVDB stores, so
        // the IMDb id goes first.
        let imdb_id = ids
            .imdb_id
            .as_deref()
            .map(|raw| {
                bowerbird_core::title::imdb_id(raw).ok_or_else(|| {
                    OperationError::new(
                        ErrorKind::InvalidInput,
                        format!("{raw} is not an IMDb id such as tt1160419"),
                    )
                })
            })
            .transpose()?;
        let remote = match (imdb_id, ids.tmdb_id) {
            (Some(imdb_id), _) => imdb_id,
            (None, Some(tmdb_id)) => tmdb_id.to_string(),
            (None, None) => {
                return Err(OperationError::new(
                    ErrorKind::InvalidInput,
                    "no tvdb_id, tmdb_id or imdb_id to look up",
                ));
            }
        };
        let found: Answer<Option<Vec<ByRemoteId>>> =
            self.get(&format!("/search/remoteid/{remote}"), &[]).await?;
        found
            .data
            .unwrap_or_default()
            .into_iter()
            .find_map(|record| record.series)
            .map(|series| series.id)
            .ok_or_else(|| {
                OperationError::new(
                    ErrorKind::NotFound,
                    format!("TheTVDB has no show with the id {remote}"),
                )
            })
    }

    async fn tvdb_id_of_slug(&self, slug: &str) -> Result<u64, OperationError> {
        let series: Answer<SeriesId> = self.get(&format!("/series/slug/{slug}"), &[]).await?;
        Ok(series.data.id)
    }

    /// `None` through a relay.
    fn credentials(&self) -> Result<Option<Credentials>, OperationError> {
        let Some((settings, secrets)) = &self.own else {
            return Ok(None);
        };
        let settings = settings.get();
        let Some(name) = &settings.api_key else {
            return Err(OperationError::new(
                ErrorKind::Unavailable,
                "no TheTVDB API key is set",
            ));
        };
        let secret = |name: &bowerbird_secrets::SecretName| {
            secrets.get(name, SecretUse::part("tvdb")).ok_or_else(|| {
                OperationError::new(ErrorKind::Unavailable, format!("Secret {name} is not set"))
                    .with_hint(format!("settings_save sets it in `secrets` as {name}"))
            })
        };
        let key = secret(name)?;
        let pin = settings.pin.as_ref().map(secret).transpose()?;
        Ok(Some(Credentials { key, pin }))
    }

    /// The token of the current key and PIN, signing in for one when there is none.
    async fn token(&self, credentials: &Credentials) -> Result<Plaintext, OperationError> {
        let mut held = self.token.lock().await;
        if let Some(token) = held.as_ref().filter(|t| t.made_from == *credentials) {
            return Ok(token.value.clone());
        }
        let mut body = json!({"apikey": credentials.key.expose()});
        if let Some(pin) = &credentials.pin {
            body["pin"] = json!(pin.expose());
        }
        let signed_in: Answer<SignedIn> = self.client.post("/login", &body).await?;
        let value = Plaintext::new(signed_in.data.token);
        *held = Some(Token {
            value: value.clone(),
            made_from: credentials.clone(),
        });
        Ok(value)
    }

    /// A refused token is dropped and the call made once more with a new one: a token
    /// lasts a month.
    async fn get<T: DeserializeOwned>(
        &self,
        path: &str,
        params: &[(&str, String)],
    ) -> Result<T, OperationError> {
        let Some(credentials) = self.credentials()? else {
            return self.client.get(path, params, None).await;
        };
        let token = self.token(&credentials).await?;
        let answer = self
            .client
            .get(path, params, Some(SourceKey::Bearer(token.expose())))
            .await;
        match answer {
            Err(error) if error.kind == ErrorKind::Forbidden => {
                {
                    let mut held = self.token.lock().await;
                    if held.as_ref().is_some_and(|held| held.value == token) {
                        *held = None;
                    }
                }
                let token = self.token(&credentials).await?;
                self.client
                    .get(path, params, Some(SourceKey::Bearer(token.expose())))
                    .await
            }
            answer => answer,
        }
    }
}

impl MetadataSource for Tvdb {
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

    fn unusable(&self) -> Option<OperationError> {
        self.credentials().err()
    }

    fn calls_allowed(&self) -> Option<Frequency> {
        Some(self.client.calls_allowed())
    }

    fn search_lists_aliases(&self, _: Kind) -> bool {
        true
    }
}
