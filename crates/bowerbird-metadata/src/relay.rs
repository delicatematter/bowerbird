use std::future::Future;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use bowerbird_config::{Live, SavedSettings};
use bowerbird_core::plugin::{MetadataSource, TitleMetadata, TitleQuery};
use bowerbird_core::{
    CallContext, ErrorKind, ExternalIds, Kind, Operation, OperationError, ToolClass,
};
use bowerbird_http::{FeedbackError, MetadataClient, RelayAddress, RelayCredits};
use futures::FutureExt as _;
use futures::future::BoxFuture;
use schemars::JsonSchema;
use serde::Deserialize;

use crate::metadata_settings::{
    FilmSource, MetadataSettings, PROJECT_RELAY, RelaySettings, ShowSource,
};

/// How often the relay's Rate limit is read again.
const DAY: Duration = Duration::from_secs(24 * 3600);

/// One relay address's clients: its answers, and what it serves of itself.
pub struct Through {
    /// [`RelayFormat`](crate::RelayFormat).
    pub format: Arc<dyn MetadataSource>,
    pub about: MetadataClient,
    pub address: Arc<RelayAddress>,
}

/// Makes an address's clients.
type Connect = dyn Fn(&str) -> Through + Send + Sync;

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
}

impl Relay {
    pub fn new(
        settings: Live<MetadataSettings>,
        connect: impl Fn(&str) -> Through + Send + Sync + 'static,
        own_films: Arc<dyn MetadataSource>,
        own_shows: Arc<dyn MetadataSource>,
    ) -> Self {
        Self {
            settings,
            connect: Box::new(connect),
            connected: Mutex::default(),
            own_films,
            own_shows,
        }
    }

    /// The clients of `metadata.relay_url`; refused while it is empty.
    fn through(&self) -> Result<Arc<Through>, OperationError> {
        let address = self.settings.get().relay_url.clone();
        if address.is_empty() {
            return Err(
                OperationError::new(ErrorKind::Unavailable, "no relay address is set")
                    .with_hint(
                        "set metadata.relay_url, or another metadata.films or metadata.shows",
                    )
                    .held_back(),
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
        let through = Arc::new((self.connect)(&address));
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

    /// The relay's answer, not found included. A refusal or no answer goes on to the own key,
    /// and the sooner Retry-After of the two stands. When both fail, a relay that was held back
    /// may still answer later, so the error stays held back; one that failed did
    /// answer, whatever held the own key back.
    async fn first_answer<T, F, Fut>(&self, kind: Kind, call: F) -> Result<T, OperationError>
    where
        F: Fn(Arc<dyn MetadataSource>) -> Fut,
        Fut: Future<Output = Result<T, OperationError>>,
    {
        let through = self.through()?;
        let refused = match call(Arc::clone(&through.format)).await {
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
                    held_back: refused.held_back,
                    ..error
                })
            }
            answer => answer,
        }
    }

    /// Whether films or shows are looked up through a relay.
    fn is_on(&self) -> bool {
        let settings = self.settings.get();
        settings.films == FilmSource::Relay || settings.shows == ShowSource::Relay
    }

    /// Whether films or shows are looked up through the project's own relay.
    pub fn is_the_projects(&self) -> bool {
        self.is_on() && self.settings.get().relay_url == PROJECT_RELAY
    }

    /// Keeps to the Rate limit the relay serves, read now, each day, and after a save of
    /// `metadata`. Lookups never wait for it: until it is read, and when it cannot be, the last
    /// one kept in `saved` holds.
    pub async fn follow_rate_limit(self: Arc<Self>, saved: Arc<SavedSettings>) {
        let mut settings = self.settings.clone();
        loop {
            if self.is_on()
                && let Err(error) = self.read_rate_limit(&saved).await
            {
                tracing::debug!(%error, "the relay's rate limit was not read");
            }
            if let Ok(false) = tokio::time::timeout(DAY, settings.changed()).await {
                return;
            }
        }
    }

    async fn read_rate_limit(&self, saved: &Arc<SavedSettings>) -> Result<(), OperationError> {
        let through = self.through()?;
        let rate_limit = through.about.served_rate_limit().await?;
        through.about.set_rate_limit(rate_limit);
        let saved = Arc::clone(saved);
        let internal = |error| OperationError::new(ErrorKind::Internal, error);
        tokio::task::spawn_blocking(move || saved.keep(&RelaySettings { rate_limit }))
            .await
            .map_err(|error| internal(error.to_string()))?
            .map_err(|errors| internal(format!("keeping it: {errors:?}")))
    }

    /// Sends an agent's `report`, as JSON.
    pub async fn send_feedback(&self, report: String) -> Result<(), FeedbackError> {
        let through = self.through().map_err(FeedbackError::NotSent)?;
        through.about.send_feedback(report).await
    }

    /// What the relay says to credit; empty with no address.
    pub async fn credits(&self) -> Result<RelayCredits, OperationError> {
        if self.settings.get().relay_url.is_empty() {
            return Ok(RelayCredits::default());
        }
        self.through()?.about.credits().await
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
        self.first_answer(query.kind, move |source| async move {
            source.search(query).await
        })
        .boxed()
    }

    fn lookup<'a>(
        &'a self,
        kind: Kind,
        ids: &'a ExternalIds,
    ) -> BoxFuture<'a, Result<TitleMetadata, OperationError>> {
        self.first_answer(
            kind,
            move |source| async move { source.lookup(kind, ids).await },
        )
        .boxed()
    }

    fn tvdb_id_by_slug<'a>(&'a self, slug: &'a str) -> BoxFuture<'a, Result<u64, OperationError>> {
        self.first_answer(Kind::Show, move |source| async move {
            source.tvdb_id_by_slug(slug).await
        })
        .boxed()
    }

    fn tmdb_show<'a>(
        &'a self,
        ids: &'a ExternalIds,
    ) -> BoxFuture<'a, Result<Option<TitleMetadata>, OperationError>> {
        // `Film` names the own key for TMDB.
        self.first_answer(Kind::Film, move |source| async move {
            source.tmdb_show(ids).await
        })
        .boxed()
    }

    /// Through the relay only: the own sources count their own.
    fn requests_sent(&self) -> u64 {
        let connected = self
            .connected
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        (connected.iter())
            .map(|(_, through)| through.format.requests_sent() + through.about.requests_sent())
            .sum()
    }

    fn unusable(&self) -> Option<OperationError> {
        self.through().err()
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
    const CLASS: ToolClass = ToolClass::LiveRead;
    type Input = RelayAboutInput;
    type Output = RelayCredits;

    async fn call(
        &self,
        _: CallContext,
        _: RelayAboutInput,
    ) -> Result<RelayCredits, OperationError> {
        self.relay.credits().await
    }
}
