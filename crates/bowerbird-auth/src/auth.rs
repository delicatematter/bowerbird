use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::http::HeaderMap;
use bowerbird_core::id::{SessionId, TokenId, UserId};
use bowerbird_core::operation::ScopeRefused;
use bowerbird_core::store::{Store, StoreError, event_log};
use bowerbird_core::{
    Caller, ErrorKind, Event, EventBus, OperationError, Span, TokenScope, duration_words,
};
use bowerbird_secrets::Secrets;
use bowerbird_settings::Live;
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::Serialize;
use tokio::sync::Semaphore;
use url::Url;

use crate::auth_settings::AuthSettings;
use crate::credential::{self, Claims, NEVER};
use crate::mcp_login::{Grantor, McpLogin};
use crate::oidc::{Oidc, Vouched};
use crate::password::Password;
use crate::proxy::Proxy;
use crate::session::{KeyError, SigningKey};
use crate::sign_in_limit::SignInLimit;
use crate::token::{self, NewToken};
use crate::user::{self, Email, NewUser, User};
use crate::value::TokenValue;

#[derive(Debug, thiserror::Error)]
pub enum AuthError {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error("auth settings: {0}")]
    Settings(String),
    #[error("generating a random value: {0}")]
    Random(#[from] getrandom::Error),
    #[error("hashing a password: {0}")]
    Hash(String),
    #[error("OIDC: {0}")]
    Oidc(String),
    /// What the proxy signed does not check. `why` is for the log.
    #[error("the sign-in at {name}: {why}")]
    Proxy { name: &'static str, why: String },
    #[error("the signing keys of {0}")]
    ProxyKeys(String),
    /// Shown to the person signing in as it is.
    #[error("{0}")]
    Refused(String),
    /// Neither list lets this email in. Shown to the person signing in, never logged.
    #[error("{0} may not sign in here.")]
    NotAllowed(Email),
    /// Over `auth.password`'s limits: the seconds until an attempt fits.
    #[error("too many sign-in attempts, try again in {}", duration_words(Duration::from_secs(*.0)))]
    TooMany(u64),
    #[error("auth task: {0}")]
    Task(#[from] tokio::task::JoinError),
    #[error("the session signing key: {0}")]
    Key(#[from] KeyError),
    #[error("minting a JWT: {0}")]
    Mint(#[from] serde_json::Error),
}

const PROXY_FAILED: &str = "Proxy sign-in failed";

impl From<AuthError> for OperationError {
    fn from(error: AuthError) -> Self {
        match error {
            AuthError::Store(error) => error.into(),
            AuthError::Oidc(_) => Self::new(ErrorKind::Unavailable, error.to_string()),
            AuthError::ProxyKeys(_) => {
                Self::new(ErrorKind::Unavailable, PROXY_FAILED).with_hint("the server log says why")
            }
            AuthError::Proxy { .. } => Self::new(ErrorKind::Unauthenticated, PROXY_FAILED)
                .with_hint("the server log says why"),
            AuthError::TooMany(_) => Self::new(ErrorKind::Unavailable, error.to_string()),
            AuthError::Refused(_) | AuthError::NotAllowed(_) => {
                Self::new(ErrorKind::Forbidden, error.to_string())
            }
            _ => Self::new(ErrorKind::Internal, error.to_string()),
        }
    }
}

/// Unix seconds now. A test's clock moves on its own.
pub(crate) type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

/// Whether setup is unfinished, as `onboarding_get` answers it. May block on file I/O.
pub type SetupUnfinished = Arc<dyn Fn(&Connection) -> Result<bool, StoreError> + Send + Sync>;

/// How the setup and sign-in pages draw the OIDC button.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OidcButton {
    Absent,
    Disabled,
    Enabled,
}

/// Users, Sessions and Tokens over the store. Cheap to clone.
#[derive(Clone)]
pub struct Auth {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for Auth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Auth").finish_non_exhaustive()
    }
}

struct Inner {
    store: Store,
    bus: EventBus,
    /// The provider and `server.public_url` are built into `oidc`, `proxy` and `mcp_login` at
    /// start; the rest is read live.
    settings: Live<AuthSettings>,
    key: SigningKey,
    oidc: Option<Oidc>,
    proxy: Option<Proxy>,
    public_url: Option<Url>,
    /// Set exactly when `public_url` is: the metadata names absolute addresses.
    mcp_login: Option<McpLogin>,
    clock: Clock,
    // Each Argon2 run holds 19 MiB and a blocking thread, and sign-in is unauthenticated: a
    // burst would exhaust memory and starve the store's blocking calls. Excess waits here.
    hashing: Semaphore,
    sign_in_limit: SignInLimit,
    setup_unfinished: SetupUnfinished,
}

/// Users, and their Sessions and Tokens.
pub const TABLES: bowerbird_core::store::Tables = bowerbird_core::store::Tables {
    area: "auth",
    sql: include_str!("../tables.sql"),
    at_open: None,
};

const CONCURRENT_HASHES: usize = 2;
const DAY: i64 = 86_400;
const SESSION_DAYS: i64 = 30;

impl Auth {
    /// `public_url` is `server.public_url`. Reads the signing key, or makes it at the first start. Blocks on file I/O.
    pub fn new(
        settings: Live<AuthSettings>,
        public_url: Option<&str>,
        store: Store,
        bus: EventBus,
        secrets: Secrets,
        setup_unfinished: SetupUnfinished,
    ) -> Result<Self, AuthError> {
        Self::with_clock(
            settings,
            public_url,
            store,
            bus,
            secrets,
            setup_unfinished,
            Arc::new(bowerbird_core::date::now_seconds),
        )
    }

    pub(crate) fn with_clock(
        settings: Live<AuthSettings>,
        public_url: Option<&str>,
        store: Store,
        bus: EventBus,
        secrets: Secrets,
        setup_unfinished: SetupUnfinished,
        clock: Clock,
    ) -> Result<Self, AuthError> {
        let start = settings.get();
        let public_url = public_url
            .map(Url::parse)
            .transpose()
            .map_err(|error| AuthError::Settings(format!("public_url: {error}")))?;
        // Lacking a setting it needs, OIDC stays off and the start goes on: a `setting_needed`
        // Warning names the setting.
        let oidc = (start.oidc.as_ref())
            .filter(|_| start.oidc_on() && start.runs())
            .zip(public_url.as_ref())
            .map(|(oidc, public_url)| Oidc::new(oidc.clone(), public_url, secrets.clone()))
            .transpose()?;
        let proxy = Proxy::new(&start)?;
        let mcp_login = public_url.as_ref().map(McpLogin::new).transpose()?;
        let key = SigningKey::load_or_create(&secrets)?;
        Ok(Self {
            inner: Arc::new(Inner {
                store,
                bus,
                settings,
                key,
                oidc,
                proxy,
                public_url,
                mcp_login,
                clock,
                hashing: Semaphore::new(CONCURRENT_HASHES),
                sign_in_limit: SignInLimit::default(),
                setup_unfinished,
            }),
        })
    }

    pub(crate) fn store(&self) -> &Store {
        &self.inner.store
    }

    pub(crate) fn bus(&self) -> &EventBus {
        &self.inner.bus
    }

    /// OIDC, once its client secret is set: the page sets it with no restart.
    pub(crate) fn oidc(&self) -> Option<&Oidc> {
        self.inner.oidc.as_ref().filter(|oidc| oidc.ready())
    }

    pub(crate) fn mcp_login(&self) -> Option<&McpLogin> {
        self.inner.mcp_login.as_ref()
    }

    /// Whether a password signs in, and may be set. Turned off, it still does while no provider
    /// runs: else nobody could sign in.
    pub fn password_sign_in(&self) -> bool {
        self.inner.settings.get().password.enabled || !self.provider_running()
    }

    /// Whether `auth.provider` signs in: set at start.
    pub fn provider_running(&self) -> bool {
        self.inner.oidc.is_some() || self.inner.proxy.is_some()
    }

    /// The provider runs and the lists let nobody in.
    pub fn provider_allows_no_one(&self) -> bool {
        self.provider_running() && !self.inner.settings.get().allows_someone()
    }

    /// Someone without a password can sign in.
    pub(crate) fn provider_signs_in(&self) -> bool {
        self.oidc().is_some() || self.proxy().is_some()
    }

    pub(crate) fn proxy(&self) -> Option<&Proxy> {
        self.inner.proxy.as_ref()
    }

    /// Who the proxy signed in, as a user here; `None` without its header. Beside a password it
    /// waits for setup to finish, as the OIDC button does.
    pub(crate) async fn proxy_user(
        &self,
        headers: &HeaderMap,
    ) -> Result<Option<UserId>, AuthError> {
        let Some(proxy) = self.proxy() else {
            return Ok(None);
        };
        let Some(vouched) = proxy.vouched(headers, self.now()).await? else {
            return Ok(None);
        };
        if self.password_sign_in() && self.setup_unfinished().await? {
            return Ok(None);
        }
        self.provider_user(vouched, Caller::ProxyUser)
            .await
            .map(Some)
    }

    /// An `Origin` that is Bowerbird's own address, as the settings name it.
    pub(crate) fn served_at(&self, origin: &str) -> bool {
        let public = self.inner.public_url.as_ref().map(Url::origin);
        let proxy = self.proxy().and_then(|proxy| proxy.at.clone());
        (public.into_iter().chain(proxy)).any(|own| own.ascii_serialization() == origin)
    }

    /// Where the proxy serves Bowerbird, as far as the settings say.
    pub(crate) fn proxy_address(&self) -> Option<String> {
        let at = self.proxy()?.at.clone();
        at.or_else(|| self.inner.public_url.as_ref().map(Url::origin))
            .map(|origin| origin.ascii_serialization())
    }

    /// Whether the lists of `settings` let this user in.
    pub async fn lets_in(
        &self,
        settings: &AuthSettings,
        user: &UserId,
    ) -> Result<bool, StoreError> {
        let user = self.user(user.clone()).await?;
        Ok(settings.lets_in(&user.email).is_ok())
    }

    async fn setup_unfinished(&self) -> Result<bool, StoreError> {
        let unfinished = Arc::clone(&self.inner.setup_unfinished);
        self.store().look_up(move |c| unfinished(c)).await
    }

    /// The OIDC button on the setup and sign-in pages. With password sign-in off it is the only
    /// way in, so it stays: a refusal names the empty lists. Else it waits for setup to finish,
    /// and is disabled while it lets nobody in.
    pub async fn oidc_button(&self) -> Result<OidcButton, StoreError> {
        if self.oidc().is_none() {
            return Ok(OidcButton::Absent);
        }
        if !self.password_sign_in() {
            return Ok(OidcButton::Enabled);
        }
        if self.setup_unfinished().await? {
            return Ok(OidcButton::Absent);
        }
        Ok(if self.provider_allows_no_one() {
            OidcButton::Disabled
        } else {
            OidcButton::Enabled
        })
    }

    /// Refuses signing in with a password, and setting one: while it is off, none could
    /// sign in.
    pub(crate) fn passwords_on(&self) -> Result<(), AuthError> {
        if self.password_sign_in() {
            return Ok(());
        }
        Err(AuthError::Refused(
            "password sign-in is off (auth.password.enabled)".into(),
        ))
    }

    pub(crate) fn now(&self) -> i64 {
        (self.inner.clock)()
    }

    fn key(&self) -> &SigningKey {
        &self.inner.key
    }

    /// Exactly while no user exists.
    pub async fn setup_needed(&self) -> Result<bool, StoreError> {
        let any = self.store().look_up(user::any).await?;
        Ok(!any)
    }

    /// Who a bearer Session or Token signs in as, with the Token's scopes; `None` if it is
    /// neither, or ended. A Token without a scope is from before scopes, and no longer works.
    pub async fn verify(&self, value: &TokenValue) -> Result<Option<Caller>, AuthError> {
        let Some(claims) = self.key().read(value, self.now()) else {
            return Ok(None);
        };
        let caller = self.store().look_up(move |connection| {
            if !credential::valid(connection, &claims)? {
                return Ok(None);
            }
            Ok(match claims {
                Claims::Ui {
                    sub, by_oidc: true, ..
                } => Some(Caller::OidcUser(sub)),
                Claims::Ui { sub, .. } => Some(Caller::User(sub)),
                Claims::Token { sub, jti, .. } => {
                    let scopes = token::scopes(connection, &jti)?;
                    (!scopes.is_empty()).then_some(Caller::Token {
                        user: sub,
                        token: jti,
                        scopes,
                    })
                }
            })
        });
        Ok(caller.await?)
    }

    /// Who a request's headers sign in: its bearer, or without one the proxy. A bearer is never
    /// replaced by the proxy's identity, so an agent stays the agent.
    pub async fn caller(&self, headers: &HeaderMap) -> Result<Option<Caller>, AuthError> {
        match bowerbird_http::rest::bearer_token(headers) {
            Some(value) => self.verify(&TokenValue::new(value)).await,
            None => Ok(self.proxy_user(headers).await?.map(Caller::ProxyUser)),
        }
    }

    pub(crate) async fn user(&self, id: UserId) -> Result<User, StoreError> {
        (self.store())
            .look_up(move |connection| user::by_id(connection, &id))
            .await
    }

    /// A Session's claims, unless it is forged or ended. A Token is not one.
    pub(crate) async fn session(&self, value: &TokenValue) -> Result<Option<Claims>, AuthError> {
        let claims = self.key().read(value, self.now());
        let Some(claims @ Claims::Ui { .. }) = claims else {
            return Ok(None);
        };
        Ok(self
            .store()
            .look_up(
                move |connection| Ok(credential::valid(connection, &claims)?.then_some(claims)),
            )
            .await?)
    }

    /// Who a Token signs in as, unless it is forged or ended. A Session is not one.
    pub(crate) async fn token(&self, value: &TokenValue) -> Result<Option<Caller>, AuthError> {
        Ok(self
            .verify(value)
            .await?
            .filter(|caller| matches!(caller, Caller::Token { .. })))
    }

    /// A new Session if the email and password match. Refused while password sign-in is off,
    /// and over its limits before anything is read or hashed.
    pub async fn sign_in(
        &self,
        email: Email,
        password: Password,
    ) -> Result<Option<TokenValue>, AuthError> {
        self.passwords_on()?;
        self.take_try()?;
        let stored = self
            .store()
            .call(move |connection| user::password(connection, &email))
            .await?;
        let (user_id, hash) = match stored {
            Some(stored) => (Some(stored.user_id), stored.hash),
            None => (None, None),
        };
        let matches = self.password_matches(password, hash).await?;
        match user_id {
            Some(user_id) if matches => {
                tracing::info!(user = %user_id, "signed in");
                Ok(Some(self.start_session(user_id, false).await?))
            }
            _ => Ok(None),
        }
    }

    /// Counts one password about to be checked, or refuses it over the limits.
    fn take_try(&self) -> Result<(), AuthError> {
        (self.inner.sign_in_limit)
            .take(&self.inner.settings.get().password, Instant::now())
            .map_err(|wait| AuthError::TooMany(wait.as_secs() + u64::from(wait.subsec_nanos() > 0)))
    }

    /// Whether `current` is the user's password, or they have none yet. Counts as a sign-in
    /// try.
    pub(crate) async fn current_password_matches(
        &self,
        user_id: UserId,
        current: Password,
    ) -> Result<bool, AuthError> {
        let stored = self
            .store()
            .look_up(move |connection| user::password_hash(connection, &user_id))
            .await?;
        if stored.is_none() {
            return Ok(true);
        }
        self.take_try()?;
        self.password_matches(current, stored).await
    }

    /// Creates the first user and signs them in; `None` once any user exists. Without a
    /// display name they are called by their email's local part. Refused while password
    /// sign-in is off: the provider's first sign-in sets up instead.
    pub async fn setup(
        &self,
        email: Email,
        display_name: Option<String>,
        password: Password,
    ) -> Result<Option<TokenValue>, AuthError> {
        if !self.setup_needed().await? {
            return Ok(None);
        }
        self.passwords_on()?;
        let hash = self.hash_password(password).await?;
        let display_name =
            display_name.unwrap_or_else(|| user::display_name_cut(email.local_part()));
        // Checked again inside one store call, which holds the store's one connection: of
        // two racing setups, one adds the user and the other finds it.
        let added = self
            .store()
            .call(move |connection| {
                if user::any(connection)? {
                    return Ok(None);
                }
                let new = NewUser {
                    email,
                    display_name: Some(display_name),
                    password_hash: Some(hash),
                };
                user::add(connection, new).map(Some)
            })
            .await?;
        let Some(user) = added else {
            return Ok(None);
        };
        tracing::info!(user = %user.id, "set up with the first user");
        Ok(Some(self.start_session(user.id, false).await?))
    }

    /// The user with this email, if either list lets them in: added on their first sign-in
    /// with the provider's name for them. A removed one is refused until `user_add` adds them.
    pub(crate) async fn provider_user(
        &self,
        vouched: Vouched,
        caller: fn(UserId) -> Caller,
    ) -> Result<UserId, AuthError> {
        self.inner.settings.get().lets_in(&vouched.email)?;
        // The proxy vouches for each request, so the one writer is asked only to add.
        let email = vouched.email.clone();
        let known = (self.store()).look_up(move |connection| user::find(connection, &email));
        if let Some(user) = known.await? {
            return Ok(user.id);
        }
        let found = self
            .store()
            .call(move |connection| {
                let transaction = connection.transaction()?;
                if let Some(user) = user::find(&transaction, &vouched.email)? {
                    return Ok(Some((user.id, None)));
                }
                if user::was_removed(&transaction, &vouched.email)? {
                    return Ok(None);
                }
                let new = NewUser {
                    email: vouched.email,
                    display_name: vouched
                        .name
                        .as_deref()
                        .map(user::display_name_cut)
                        .filter(|name| !name.is_empty()),
                    password_hash: None,
                };
                let user = user::add(&transaction, new)?;
                tracing::info!(user = %user.id, "adding a user at their first sign-in");
                let logged = event_log::append(
                    &transaction,
                    &Event::UserAdded {
                        by: caller(user.id.clone()).to_string(),
                        user_id: user.id.clone(),
                        user: user.email.to_string(),
                        user_name: user.name(),
                    },
                )?;
                transaction.commit()?;
                Ok(Some((user.id, Some(logged))))
            })
            .await?;
        let Some((user_id, logged)) = found else {
            return Err(AuthError::Refused(
                "this user was removed: a person signed in must add them again".into(),
            ));
        };
        if let Some(logged) = logged {
            self.bus().publish(logged);
        }
        Ok(user_id)
    }

    pub(crate) async fn hash_password(&self, password: Password) -> Result<String, AuthError> {
        self.hashing(move || password.hash())
            .await?
            .map_err(|error| AuthError::Hash(error.to_string()))
    }

    pub(crate) async fn password_matches(
        &self,
        password: Password,
        hash: Option<String>,
    ) -> Result<bool, AuthError> {
        self.hashing(move || password.verify(hash.as_deref())).await
    }

    async fn hashing<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> Result<T, AuthError> {
        let _permit = self
            .inner
            .hashing
            .acquire()
            .await
            .map_err(|_| AuthError::Hash("the hashing limit closed".into()))?;
        Ok(tokio::task::spawn_blocking(work).await?)
    }

    /// A new Session's JWT.
    pub(crate) async fn start_session(
        &self,
        user_id: UserId,
        by_oidc: bool,
    ) -> Result<TokenValue, AuthError> {
        let now = self.now();
        let claims = Claims::Ui {
            sub: user_id,
            jti: SessionId::generate(),
            exp: now + SESSION_DAYS * DAY,
            by_oidc,
        };
        let jwt = self.key().mint(&claims)?;
        self.store()
            .call(move |connection| credential::add(connection, &claims, None, now))
            .await?;
        Ok(jwt)
    }

    /// Logs a call refused for a Token's scopes, so a person sees which one it lacks.
    pub(crate) async fn log_scope_refused(&self, refused: ScopeRefused) {
        let event = Event::TokenRefused {
            by: refused.caller.to_string(),
            operation: refused.operation.to_owned(),
            scopes: refused.lacks,
        };
        let logged = (self.store())
            .call(move |connection| event_log::append(connection, &event))
            .await;
        match logged {
            Ok(logged) => self.bus().publish(logged),
            Err(error) => tracing::error!(%error, "logging a refused call"),
        }
    }

    /// A new Token's JWT for the person who allowed it, named for the agent, and its lifetime in
    /// seconds. None once their Session ended, as at a password change, or they were removed.
    pub(crate) async fn start_token(
        &self,
        by: Grantor,
        name: String,
        scopes: BTreeSet<TokenScope>,
    ) -> Result<Option<(TokenValue, i64)>, AuthError> {
        if self.mcp_login().is_none() {
            return Err(AuthError::Settings("MCP login needs public_url".into()));
        }
        let now = self.now();
        let lifetime = self.inner.settings.get().token_lifetime.as_i64();
        let new = NewToken {
            id: TokenId::generate(),
            user: by.user_id().clone(),
            name,
            scopes,
            expires_at: Some(now + lifetime),
        };
        let jwt = self.key().mint(&new.claims())?;
        let logged = self
            .store()
            .call(move |connection| {
                let still = match &by {
                    Grantor::Session(claims) => credential::valid(connection, claims)?,
                    Grantor::ProxyUser(id) => user::read(connection, id)?.is_some(),
                };
                if !still {
                    return Ok(None);
                }
                Ok(Some(token::add(connection, &new, now)?.1))
            })
            .await?;
        let Some(logged) = logged else {
            return Ok(None);
        };
        self.bus().publish(logged);
        Ok(Some((jwt, lifetime)))
    }

    /// A new Token a person made, and its JWT. Without a `lifetime` one that only reads
    /// `/metrics` never ends, and any other lasts `auth.token_lifetime`.
    pub(crate) async fn start_made_token(
        &self,
        user: UserId,
        name: String,
        scopes: BTreeSet<TokenScope>,
        lifetime: Option<Span>,
    ) -> Result<(token::Token, TokenValue), AuthError> {
        let now = self.now();
        let lifetime = lifetime.or_else(|| {
            (!token::metrics_alone(&scopes)).then(|| self.inner.settings.get().token_lifetime)
        });
        // However long, one with a lifetime is never stored as one that never ends.
        let expires_at = lifetime.map(|lifetime| (now + lifetime.as_i64()).min(NEVER - 1));
        let new = NewToken {
            id: TokenId::generate(),
            user,
            name,
            scopes,
            expires_at,
        };
        let jwt = self.key().mint(&new.claims())?;
        let (token, logged) = self
            .store()
            .call(move |connection| token::add(connection, &new, now))
            .await?;
        self.bus().publish(logged);
        Ok((token, jwt))
    }

    /// Sign-out: the Session's row goes. Anything but a valid Session is ignored.
    pub async fn end_session(&self, value: &TokenValue) -> Result<(), AuthError> {
        let Some(Claims::Ui { jti, .. }) = self.session(value).await? else {
            return Ok(());
        };
        self.store()
            .call(move |connection| credential::end_session(connection, &jti))
            .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {

    use super::*;

    fn email(text: &str) -> Email {
        text.parse().unwrap()
    }

    async fn fresh(dir: &tempfile::TempDir) -> Auth {
        let store = Store::open(dir.path().join("test.db"), &[TABLES]).unwrap();
        let (_secrets, secrets) = bowerbird_secrets::testing::secrets();
        let (_settings, _saved, live) =
            bowerbird_settings::testing::started(&AuthSettings::default());
        Auth::new(
            live,
            None,
            store,
            EventBus::default(),
            secrets,
            Arc::new(|_| Ok(false)),
        )
        .unwrap()
    }

    async fn auth(dir: &tempfile::TempDir) -> (Auth, UserId) {
        let auth = fresh(dir).await;
        let value = auth
            .setup(email("ada@example.com"), None, "correct horse".into())
            .await
            .unwrap()
            .unwrap();
        let caller = auth.verify(&value).await.unwrap();
        let Some(Caller::User(user)) = caller else {
            panic!("setup signs in a user: {caller:?}");
        };
        (auth, user)
    }

    fn signed_in(user: &UserId) -> Option<Caller> {
        Some(Caller::User(user.clone()))
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_request_signs_in_while_the_writer_and_every_long_read_are_busy() {
        let dir = tempfile::tempdir().unwrap();
        let (auth, user) = auth(&dir).await;
        let session = auth
            .sign_in(email("ada@example.com"), "correct horse".into())
            .await
            .unwrap()
            .unwrap();
        let (entered, inside) = std::sync::mpsc::channel();
        let mut held = Vec::new();
        for read in [false, true, true, true, true] {
            let (release, gate) = std::sync::mpsc::channel::<()>();
            let entered = entered.clone();
            let hold = move |_: &mut rusqlite::Connection| {
                entered.send(()).unwrap();
                gate.recv().unwrap();
                Ok(())
            };
            let store = auth.store();
            let running = if read {
                tokio::spawn(store.read(hold))
            } else {
                tokio::spawn(store.call(hold))
            };
            held.push((release, running));
        }
        tokio::task::spawn_blocking(move || (0..5).for_each(|_| inside.recv().unwrap()))
            .await
            .unwrap();
        let signed = tokio::time::timeout(std::time::Duration::from_secs(30), async {
            (
                auth.verify(&session).await.unwrap(),
                auth.session(&session).await.unwrap().is_some(),
                auth.setup_needed().await.unwrap(),
            )
        })
        .await
        .expect("a sign-in waits for nothing");
        assert_eq!(signed, (signed_in(&user), true, false));
        for (release, running) in held {
            release.send(()).unwrap();
            running.await.unwrap().unwrap();
        }
    }

    #[tokio::test]
    async fn setup_makes_the_first_user_only() {
        let dir = tempfile::tempdir().unwrap();
        let auth = fresh(&dir).await;
        assert!(auth.setup_needed().await.unwrap(), "fresh");
        // This layer still takes a short password: a stored one signs in.
        auth.setup(email("Root@Root.local"), None, "root".into())
            .await
            .unwrap()
            .unwrap();
        assert!(!auth.setup_needed().await.unwrap(), "a user exists");
        let root = auth
            .sign_in(email("root@root.local"), "root".into())
            .await
            .unwrap();
        assert!(root.is_some(), "the email is normalized");
        let again = auth
            .setup(email("eve@example.com"), None, "correct horse".into())
            .await
            .unwrap();
        assert!(again.is_none(), "setup runs once");
    }

    #[tokio::test]
    async fn of_two_racing_setups_one_wins() {
        let dir = tempfile::tempdir().unwrap();
        let auth = fresh(&dir).await;
        let (ada, eve) = tokio::join!(
            auth.setup(email("ada@example.com"), None, "a".into()),
            auth.setup(email("eve@example.com"), None, "e".into()),
        );
        let won = [ada.unwrap(), eve.unwrap()]
            .iter()
            .filter(|session| session.is_some())
            .count();
        assert_eq!(won, 1);
        let users = auth
            .store()
            .call(|connection| user::list(connection))
            .await
            .unwrap();
        assert_eq!(users.len(), 1);
    }

    #[tokio::test]
    async fn a_restart_keeps_the_user_and_a_wiped_store_sets_up_again() {
        let dir = tempfile::tempdir().unwrap();
        drop(auth(&dir).await);
        let restarted = fresh(&dir).await;
        assert!(!restarted.setup_needed().await.unwrap());
        let signed_in = restarted
            .sign_in(email("ada@example.com"), "correct horse".into())
            .await
            .unwrap();
        assert!(signed_in.is_some());
        let wiped = tempfile::tempdir().unwrap();
        assert!(fresh(&wiped).await.setup_needed().await.unwrap());
    }

    #[tokio::test]
    async fn sign_in_needs_the_right_password() {
        let dir = tempfile::tempdir().unwrap();
        let (auth, ada) = auth(&dir).await;
        let wrong = auth
            .sign_in(email("ada@example.com"), "wrong horse".into())
            .await;
        assert!(wrong.unwrap().is_none(), "wrong password signs nobody in");
        let unknown = auth
            .sign_in(email("bob@example.com"), "correct horse".into())
            .await;
        assert!(unknown.unwrap().is_none(), "unknown user signs nobody in");

        let value = auth
            .sign_in(email("ADA@example.com"), "correct horse".into())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(auth.verify(&value).await.unwrap(), signed_in(&ada));
    }
}
