use std::future::Future;
use std::sync::{Arc, Mutex, PoisonError};

use bowerbird_core::plugin::{MetadataSource, TitleMetadata, TitleQuery};
use bowerbird_core::{
    CallContext, ErrorKind, ExternalIds, Frequency, Kind, Operation, OperationError,
};
use bowerbird_http::MetadataClient;
use bowerbird_settings::Live;
use futures::FutureExt as _;
use futures::future::BoxFuture;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::metadata_settings::RelaySettings;

/// One relay address's clients: TMDB's for films, TheTVDB's for shows, and the relay's own.
pub struct Through {
    pub films: Arc<dyn MetadataSource>,
    pub shows: Arc<dyn MetadataSource>,
    pub about: MetadataClient,
}

/// Films from TMDB and shows from TheTVDB through `relay.addresses`, in order. When every
/// address refuses or does not answer, the own key for that Kind is used if set; else the
/// last refusal stands, which `Watched` raises as one `metadata_unavailable`.
pub struct Relay {
    settings: Live<RelaySettings>,
    connect: Box<dyn Fn(&str) -> Through + Send + Sync>,
    /// Clients per address, made at its first call: addresses change with a save.
    connected: Mutex<Vec<(String, Arc<Through>)>>,
    /// TMDB with `tmdb.api_key`.
    own_films: Arc<dyn MetadataSource>,
    /// TheTVDB with `tvdb.api_key`.
    own_shows: Arc<dyn MetadataSource>,
}

impl Relay {
    pub fn new(
        settings: Live<RelaySettings>,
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

    fn through(&self, address: &str) -> Arc<Through> {
        let mut connected = self
            .connected
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some((_, through)) = connected.iter().find(|(known, _)| known == address) {
            return Arc::clone(through);
        }
        let through = Arc::new((self.connect)(address));
        connected.push((address.to_owned(), Arc::clone(&through)));
        through
    }

    fn addresses(&self) -> Result<Vec<String>, OperationError> {
        let addresses = self.settings.get().addresses.clone();
        if addresses.is_empty() {
            return Err(
                OperationError::new(ErrorKind::Unavailable, "no relay address is set")
                    .with_hint("set relay.addresses, or another metadata.films or metadata.shows"),
            );
        }
        Ok(addresses)
    }

    fn own(&self, kind: Kind) -> &Arc<dyn MetadataSource> {
        if kind.is_show() {
            &self.own_shows
        } else {
            &self.own_films
        }
    }

    /// The first answer: not found is one. A refusal or no answer goes on to the next.
    async fn first_answer<T, F, Fut>(&self, kind: Kind, call: F) -> Result<T, OperationError>
    where
        F: Fn(Arc<dyn MetadataSource>) -> Fut,
        Fut: Future<Output = Result<T, OperationError>>,
    {
        let mut asked: Vec<Arc<dyn MetadataSource>> = Vec::new();
        for address in self.addresses()? {
            let through = self.through(&address);
            asked.push(Arc::clone(if kind.is_show() {
                &through.shows
            } else {
                &through.films
            }));
        }
        let own = self.own(kind);
        if own.unusable().is_none() {
            asked.push(Arc::clone(own));
        }
        let mut refused = None;
        for source in asked {
            match call(source).await {
                // Any refusal, a 400 included: the next address or the own key may answer.
                Err(error)
                    if matches!(error.kind, ErrorKind::Unavailable | ErrorKind::Forbidden) =>
                {
                    refused = Some(error);
                }
                answer => return answer,
            }
        }
        Err(refused.unwrap_or_else(|| {
            OperationError::new(ErrorKind::Unavailable, "no relay address is set")
        }))
    }

    /// What the first address that answers says to credit; empty with no address.
    pub async fn about(&self) -> Result<About, OperationError> {
        let addresses = self.settings.get().addresses.clone();
        let mut refused = None;
        for address in addresses {
            let through = self.through(&address);
            match through.about.get("/about", &[], None).await {
                Ok(about) => return Ok(about),
                Err(error) => refused = Some(error),
            }
        }
        refused.map_or_else(|| Ok(About::default()), Err)
    }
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
                    + through.about.requests_sent()
            })
            .sum()
    }

    fn searches_whole(&self, kind: Kind) -> bool {
        self.own(kind).searches_whole(kind)
    }

    fn unusable(&self) -> Option<OperationError> {
        self.addresses().err()
    }

    /// The first address's: every address has the same.
    fn calls_allowed(&self) -> Option<Frequency> {
        let address = self.addresses().ok()?.into_iter().next()?;
        self.through(&address).films.calls_allowed()
    }
}

/// The relay's `/about`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct About {
    pub upstreams: Vec<Upstream>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Upstream {
    /// `tmdb` or `tvdb`.
    pub name: String,
    /// The text to show.
    pub attribution: String,
    pub terms: String,
    pub link: String,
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
    type Output = About;

    async fn call(&self, _: CallContext, _: RelayAboutInput) -> Result<About, OperationError> {
        self.relay.about().await
    }
}
