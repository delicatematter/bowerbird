use std::future::Future;
use std::sync::{Arc, Mutex, PoisonError};

use bowerbird_core::plugin::{MetadataSource, TitleMetadata, TitleQuery};
use bowerbird_core::{
    CallContext, ErrorKind, ExternalIds, Frequency, Kind, Operation, OperationError,
};
use bowerbird_http::{HttpError, MetadataClient, RelayAddress};
use bowerbird_settings::Live;
use futures::FutureExt as _;
use futures::future::BoxFuture;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::RelayFormat;
use crate::metadata_settings::RelaySettings;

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

/// Films from TMDB and shows from TheTVDB through `relay.addresses`, in order. When every
/// address refuses or does not answer, the own key for that Kind is used if set; else the
/// last refusal stands, which `Watched` raises as one `metadata_unavailable`.
pub struct Relay {
    settings: Live<RelaySettings>,
    connect: Box<Connect>,
    /// Clients per address, made at its first call: addresses change with a save.
    connected: Mutex<Vec<(String, Arc<Through>)>>,
    /// TMDB with `tmdb.api_key`.
    own_films: Arc<dyn MetadataSource>,
    /// TheTVDB with `tvdb.api_key`.
    own_shows: Arc<dyn MetadataSource>,
    /// One fetch of a config document at a time.
    fetching: tokio::sync::Mutex<()>,
}

impl Relay {
    pub fn new(
        settings: Live<RelaySettings>,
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

    fn through(&self, address: &str) -> Result<Arc<Through>, OperationError> {
        let mut connected = self
            .connected
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some((_, through)) = connected.iter().find(|(known, _)| known == address) {
            return Ok(Arc::clone(through));
        }
        let through = Arc::new((self.connect)(address)?);
        connected.push((address.to_owned(), Arc::clone(&through)));
        Ok(through)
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
        let fetched = through.about.relay_document().await;
        let limit = match &fetched {
            Ok(document) => through.address.follow_fetched(document.clone()),
            Err(_) => (through.address).follow_kept(through.about.kept_document().await),
        };
        through.about.pace(limit);
        fetched.map(|_| ())
    }

    /// The first answer: not found is one. A refusal or no answer goes on to the next, and
    /// the soonest Retry-After among them stands. An address's document is read when it is
    /// reached.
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
        let addresses = self.addresses()?;
        let own = self.own(kind);
        let own = own.unusable().is_none().then(|| Arc::clone(own));
        let mut refused: Option<OperationError> = None;
        for at in 0..=addresses.len() {
            let source = match addresses.get(at) {
                Some(address) => {
                    let through = self.through(address)?;
                    if let Err(error) = self.follow(&through).await {
                        tracing::debug!(%address, %error, "the relay's config document was not fetched");
                    }
                    Arc::clone(through.source(kind, in_format))
                }
                None => match &own {
                    Some(own) => Arc::clone(own),
                    None => break,
                },
            };
            match call(source).await {
                // Any refusal, a 400 included: the next address or the own key may answer.
                Err(error)
                    if matches!(error.kind, ErrorKind::Unavailable | ErrorKind::Forbidden) =>
                {
                    let sooner = (refused.as_ref()).and_then(|earlier| earlier.retry_after);
                    let retry_after = sooner.into_iter().chain(error.retry_after).min();
                    refused = Some(OperationError {
                        retry_after,
                        ..error
                    });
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
            let through = self.through(&address)?;
            if let Err(error) = self.follow(&through).await {
                refused = Some(error);
            }
            if let Some(document) = through.address.document() {
                return serde_json::from_value(document).map_err(|e| through.about.unreadable(e));
            }
            // Not due again yet, and nothing held from before.
            refused.get_or_insert_with(|| {
                OperationError::new(
                    ErrorKind::Unavailable,
                    format!("{address} served no /about"),
                )
            });
        }
        refused.map_or_else(|| Ok(About::default()), Err)
    }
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

    fn searches_whole(&self, kind: Kind) -> bool {
        self.own(kind).searches_whole(kind)
    }

    fn unusable(&self) -> Option<OperationError> {
        self.addresses().err()
    }

    /// The first address's, which is asked first.
    fn calls_allowed(&self) -> Option<Frequency> {
        let address = self.addresses().ok()?.into_iter().next()?;
        self.through(&address).ok()?.films.calls_allowed()
    }

    fn too_old(&self) -> bool {
        let Ok(addresses) = self.addresses() else {
            return false;
        };
        (addresses.iter()).all(|address| {
            self.through(address)
                .is_ok_and(|through| through.address.too_old())
        })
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
