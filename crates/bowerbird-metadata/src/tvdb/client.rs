use bowerbird_core::plugin::{
    EpisodeOrderName, MetadataSource, MetadataSourceName, TitleMetadata, TitleQuery,
};
use bowerbird_core::{ErrorKind, ExternalIds, Frequency, Kind, OperationError};
use bowerbird_http::cache::{CacheError, Caches};
use bowerbird_http::{HttpClient, MetadataClient, SourceKey};
use bowerbird_secrets::{Plaintext, SecretUse, Secrets};
use bowerbird_settings::Live;
use futures::FutureExt as _;
use futures::future::BoxFuture;
use serde::de::DeserializeOwned;
use serde_json::json;
use tokio::sync::Mutex;

use crate::sources::found;
use crate::tvdb::tvdb_settings::TvdbSettings;
use bowerbird_upstream::request::Request;
use bowerbird_upstream::tvdb::{
    self, Answer, ByRemoteId, Episode, EpisodePage, MAX_PAGES, SearchResult, Series, SeriesId,
    SignedIn,
};

/// TheTVDB's API v4, unless a test points [`Tvdb::new`] elsewhere.
pub const API: &str = "https://api4.thetvdb.com/v4";

/// The Metadata source for shows, from TheTVDB with your key.
pub struct Tvdb {
    client: MetadataClient,
    /// Where the key and PIN are read.
    settings: Live<TvdbSettings>,
    secrets: Secrets,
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
            settings,
            secrets,
            token: Mutex::new(None),
        })
    }

    async fn search_shows(&self, query: &TitleQuery) -> Result<Vec<TitleMetadata>, OperationError> {
        let found: Answer<Option<Vec<SearchResult>>> = self
            .get(&tvdb::search(&query.name, query.year.map(u32::from)))
            .await?;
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
        let series: Answer<Series> = self.get(&tvdb::series(tvdb_id)).await?;
        let series = series.data;
        let aired = self.episodes(tvdb_id, None).await?;
        let mut orders = Vec::new();
        for order in series.orders() {
            orders.push((order, self.episodes(tvdb_id, Some(order)).await?));
        }
        Ok(series.into_metadata(kind, aired, orders))
    }

    /// Every page of one order's episodes.
    async fn episodes(
        &self,
        id: u64,
        order: Option<EpisodeOrderName>,
    ) -> Result<Vec<Episode>, OperationError> {
        let mut episodes = Vec::new();
        for page in 0..MAX_PAGES {
            let asked = self.get(&tvdb::episodes(id, order, page)).await;
            let answer: Option<Answer<EpisodePage>> = found(asked)?;
            let Some(answer) = answer else {
                return Ok(episodes);
            };
            let more = answer.has_next();
            episodes.extend(answer.data.episodes);
            if !more {
                return Ok(episodes);
            }
        }
        Err(OperationError::new(
            ErrorKind::Unavailable,
            format!("TheTVDB lists more than {MAX_PAGES} pages of episodes for {id}"),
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
        let records: Answer<Option<Vec<ByRemoteId>>> =
            self.get(&tvdb::by_remote_id(&remote)).await?;
        records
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
        let series: Answer<SeriesId> = self.get(&tvdb::by_slug(slug)).await?;
        Ok(series.data.id)
    }

    fn credentials(&self) -> Result<Credentials, OperationError> {
        let settings = self.settings.get();
        let Some(name) = &settings.api_key else {
            return Err(OperationError::new(
                ErrorKind::Unavailable,
                "no TheTVDB API key is set",
            ));
        };
        let secret = |name: &bowerbird_secrets::SecretName| {
            self.secrets
                .get(name, SecretUse::part("tvdb"))
                .ok_or_else(|| {
                    OperationError::new(ErrorKind::Unavailable, format!("Secret {name} is not set"))
                        .with_hint(format!("settings_save sets it in `secrets` as {name}"))
                })
        };
        let key = secret(name)?;
        let pin = settings.pin.as_ref().map(secret).transpose()?;
        Ok(Credentials { key, pin })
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
        Request { path, query }: &Request,
    ) -> Result<T, OperationError> {
        let credentials = self.credentials()?;
        let token = self.token(&credentials).await?;
        let answer = self
            .client
            .get(path, query, Some(SourceKey::Bearer(token.expose())))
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
                    .get(path, query, Some(SourceKey::Bearer(token.expose())))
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
