use std::future::Future;
use std::sync::{Arc, Mutex, PoisonError};

use bowerbird_core::plugin::{MetadataSource, TitleMetadata, TitleQuery};
use bowerbird_core::{
    CallContext, ErrorKind, ExternalIds, Frequency, Kind, Operation, OperationError,
};
use bowerbird_http::{HttpError, MetadataClient, RelayAddress, RelayConfig};
use bowerbird_settings::Live;
use futures::FutureExt as _;
use futures::future::BoxFuture;
use schemars::JsonSchema;
use serde::Deserialize;

use crate::RelayFormat;
use crate::metadata_settings::MetadataSettings;

/// One relay address's clients: TMDB's for films, TheTVDB's for shows, the relay's own
/// paths, and its config document.
pub struct Through {
    pub films: Arc<dyn MetadataSource>,
    pub shows: Arc<dyn MetadataSource>,
    /// [`RelayFormat`].
    pub format: Arc<dyn MetadataSource>,
    pub about: MetadataClient,
    pub address: Arc<RelayAddress>,
}

impl Through {
    /// The relay's own paths where its document lists them for `kind` and they `take` the
    /// call; else the upstream's, passed through.
    fn source(&self, kind: Kind, take: bool) -> &Arc<dyn MetadataSource> {
        if take && self.address.serves_format(kind) {
            &self.format
        } else if kind.is_show() {
            &self.shows
        } else {
            &self.films
        }
    }
}

/// Makes an address's clients.
type Connect = dyn Fn(&str) -> Result<Through, HttpError> + Send + Sync;

/// Films from TMDB and shows from TheTVDB through `metadata.relay_url`. When the relay refuses or
/// does not answer, the own key for that Kind is used if set; else the refusal stands, which
/// `Watched` raises as one `metadata_unavailable`.
pub struct Relay {
    settings: Live<MetadataSettings>,
    connect: Box<Connect>,
    /// The address's clients, made at its first call: a save may change the address.
    connected: Mutex<Option<(String, Arc<Through>)>>,
    /// TMDB with `tmdb.api_key`.
    own_films: Arc<dyn MetadataSource>,
    /// TheTVDB with `tvdb.api_key`.
    own_shows: Arc<dyn MetadataSource>,
    /// One fetch of a config document at a time.
    fetching: tokio::sync::Mutex<()>,
}

impl Relay {
    pub fn new(
        settings: Live<MetadataSettings>,
        connect: impl Fn(&str) -> Result<Through, HttpError> + Send + Sync + 'static,
        own_films: Arc<dyn MetadataSource>,
        own_shows: Arc<dyn MetadataSource>,
    ) -> Self {
        Self {
            settings,
            connect: Box::new(connect),
            connected: Mutex::default(),
            own_films,
            own_shows,
            fetching: tokio::sync::Mutex::default(),
        }
    }

    /// The clients of `metadata.relay_url`; refused while it is empty.
    fn through(&self) -> Result<Arc<Through>, OperationError> {
        let address = self.settings.get().relay_url.clone();
        if address.is_empty() {
            return Err(
                OperationError::new(ErrorKind::Unavailable, "no relay address is set").with_hint(
                    "set metadata.relay_url, or another metadata.films or metadata.shows",
                ),
            );
        }
        let mut connected = self
            .connected
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some((known, through)) = connected.as_ref()
            && *known == address
        {
            return Ok(Arc::clone(through));
        }
        let through = Arc::new((self.connect)(&address)?);
        *connected = Some((address, Arc::clone(&through)));
        Ok(through)
    }

    fn own(&self, kind: Kind) -> &Arc<dyn MetadataSource> {
        if kind.is_show() {
            &self.own_shows
        } else {
            &self.own_films
        }
    }

    /// Reads the address's config document when due, and keeps to its pace. Fetched or
    /// not, the address goes on with the one kept, else the built-in defaults.
    async fn follow(&self, through: &Through) -> Result<(), OperationError> {
        if !through.address.due() {
            return Ok(());
        }
        let _one = self.fetching.lock().await;
        if !through.address.due() {
            return Ok(());
        }
        let (limit, fetched) = match through.about.relay_document().await {
            Ok(document) => (through.address.follow_fetched(document), Ok(())),
            Err(error) => {
                let kept = through.about.kept_document().await;
                (through.address.follow_kept(kept), Err(error))
            }
        };
        through.about.pace(limit);
        fetched
    }

    /// The relay's answer, not found included. A refusal or no answer goes on to the own key,
    /// and the sooner Retry-After of the two stands. The document is read when due.
    /// `in_format`: the relay's own paths take the call.
    async fn first_answer<T, F, Fut>(
        &self,
        kind: Kind,
        in_format: bool,
        call: F,
    ) -> Result<T, OperationError>
    where
        F: Fn(Arc<dyn MetadataSource>) -> Fut,
        Fut: Future<Output = Result<T, OperationError>>,
    {
        let through = self.through()?;
        if let Err(error) = self.follow(&through).await {
            let address = through.address.address();
            tracing::debug!(%address, %error, "the relay's config document was not fetched");
        }
        let refused = match call(Arc::clone(through.source(kind, in_format))).await {
            // Any refusal, a 400 included: the own key may answer.
            Err(error) if refusal(&error) => error,
            answer => return answer,
        };
        let own = self.own(kind);
        if own.unusable().is_some() {
            return Err(refused);
        }
        match call(Arc::clone(own)).await {
            Err(error) if refusal(&error) => {
                let retry_after = refused
                    .retry_after
                    .into_iter()
                    .chain(error.retry_after)
                    .min();
                Err(OperationError {
                    retry_after,
                    ..error
                })
            }
            answer => answer,
        }
    }

    /// What the relay says to credit; empty with no address.
    pub async fn about(&self) -> Result<RelayConfig, OperationError> {
        if self.settings.get().relay_url.is_empty() {
            return Ok(RelayConfig::default());
        }
        let through = self.through()?;
        let fetched = self.follow(&through).await;
        match through.address.document() {
            Some(document) => Ok(document),
            None => Err(fetched.err().unwrap_or_else(|| {
                // Not due again yet, and nothing held from before.
                let address = through.address.address();
                OperationError::new(
                    ErrorKind::Unavailable,
                    format!("{address} served no /about"),
                )
            })),
        }
    }
}

fn refusal(error: &OperationError) -> bool {
    matches!(error.kind, ErrorKind::Unavailable | ErrorKind::Forbidden)
}

impl MetadataSource for Relay {
    fn search<'a>(
        &'a self,
        query: &'a TitleQuery,
    ) -> BoxFuture<'a, Result<Vec<TitleMetadata>, OperationError>> {
        self.first_answer(query.kind, true, move |source| async move {
            source.search(query).await
        })
        .boxed()
    }

    fn lookup<'a>(
        &'a self,
        kind: Kind,
        ids: &'a ExternalIds,
    ) -> BoxFuture<'a, Result<TitleMetadata, OperationError>> {
        let in_format = RelayFormat::path(kind, ids).is_some();
        self.first_answer(kind, in_format, move |source| async move {
            source.lookup(kind, ids).await
        })
        .boxed()
    }

    fn tvdb_id_by_slug<'a>(&'a self, slug: &'a str) -> BoxFuture<'a, Result<u64, OperationError>> {
        // The relay's own paths read no slug.
        self.first_answer(Kind::Show, false, move |source| async move {
            source.tvdb_id_by_slug(slug).await
        })
        .boxed()
    }

    fn tmdb_show<'a>(
        &'a self,
        ids: &'a ExternalIds,
    ) -> BoxFuture<'a, Result<Option<TitleMetadata>, OperationError>> {
        // `Film` names TMDB's clients: the relay's own show paths answer from TheTVDB.
        let asked = self.first_answer(Kind::Film, false, move |source| async move {
            source.lookup(Kind::Show, ids).await
        });
        async move { crate::sources::found(asked.await) }.boxed()
    }

    /// Through the relay only: the own sources count their own.
    fn requests_sent(&self) -> u64 {
        let connected = self
            .connected
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        (connected.iter())
            .map(|(_, through)| {
                through.films.requests_sent()
                    + through.shows.requests_sent()
                    + through.format.requests_sent()
                    + through.about.requests_sent()
            })
            .sum()
    }

    fn unusable(&self) -> Option<OperationError> {
        self.through().err()
    }

    fn calls_allowed(&self) -> Option<Frequency> {
        self.through().ok()?.films.calls_allowed()
    }

    fn too_old(&self) -> bool {
        self.through()
            .is_ok_and(|through| through.address.too_old())
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RelayAboutInput {}

pub struct RelayAbout {
    pub relay: Arc<Relay>,
}

impl Operation for RelayAbout {
    const NAME: &'static str = "relay_about";
    const DESCRIPTION: &'static str = "The relay's credit for each source.";
    const READ_ONLY: bool = true;
    type Input = RelayAboutInput;
    type Output = RelayConfig;

    async fn call(
        &self,
        _: CallContext,
        _: RelayAboutInput,
    ) -> Result<RelayConfig, OperationError> {
        self.relay.about().await
    }
}
