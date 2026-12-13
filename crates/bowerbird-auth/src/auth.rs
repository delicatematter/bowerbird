use std::sync::{Arc, OnceLock};

use bowerbird_core::id::{TokenId, UserId};
use bowerbird_core::{Caller, ErrorKind, EventBus, OperationError};
use bowerbird_secrets::Secrets;
use bowerbird_store::{Store, StoreError};
use tokio::sync::Semaphore;
use url::Url;

use crate::auth_settings::AuthSettings;
use crate::mcp_login::McpLogin;
use crate::oidc::{Oidc, Vouched};
use crate::password;
use crate::session::{self, KeyError, SessionClaims, SigningKey};
use crate::token::{self, TokenClaims};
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
    /// Shown to the person signing in as it is.
    #[error("{0}")]
    Refused(String),
    #[error("auth task: {0}")]
    Task(#[from] tokio::task::JoinError),
    #[error("the Session signing key: {0}")]
    Key(#[from] KeyError),
    #[error("the signing key is not loaded")]
    NoKey,
    #[error("minting a JWT: {0}")]
    Mint(#[from] serde_json::Error),
}

impl From<AuthError> for OperationError {
    fn from(error: AuthError) -> Self {
        match error {
            AuthError::Store(error) => error.into(),
            AuthError::Oidc(_) => Self::new(ErrorKind::Unavailable, error.to_string()),
            AuthError::Refused(_) => Self::new(ErrorKind::Forbidden, error.to_string()),
            _ => Self::new(ErrorKind::Internal, error.to_string()),
        }
    }
}

/// Unix seconds now. A test's clock moves on its own.
pub(crate) type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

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
    secrets: Secrets,
    session_days: u32,
    token_days: u32,
    /// Loaded by `serve` alone: no other command mints or checks a JWT.
    key: OnceLock<SigningKey>,
    password: bool,
    oidc: Option<Oidc>,
    /// Set exactly when `public_url` is: the metadata names absolute addresses.
    mcp_login: Option<McpLogin>,
    clock: Clock,
    // Each Argon2 run holds 19 MiB and a blocking thread, and sign-in is unauthenticated: a
    // burst would exhaust memory and starve the store's blocking calls. Excess waits here.
    hashing: Semaphore,
}

/// Users, revoked Sessions and Tokens.
pub const TABLES: bowerbird_store::Tables = bowerbird_store::Tables {
    area: "auth",
    sql: include_str!("../tables.sql"),
};

const CONCURRENT_HASHES: usize = 2;
const DAY: i64 = 86_400;

impl Auth {
    pub fn new(
        settings: AuthSettings,
        store: Store,
        bus: EventBus,
        secrets: Secrets,
    ) -> Result<Self, AuthError> {
        Self::with_clock(
            settings,
            store,
            bus,
            secrets,
            Arc::new(bowerbird_core::date::now_seconds),
        )
    }

    pub(crate) fn with_clock(
        settings: AuthSettings,
        store: Store,
        bus: EventBus,
        secrets: Secrets,
        clock: Clock,
    ) -> Result<Self, AuthError> {
        if settings.session_days == 0 || settings.token_days == 0 {
            return Err(AuthError::Settings(
                "session_days and token_days must be at least 1".into(),
            ));
        }
        if !settings.password && settings.oidc.is_none() {
            return Err(AuthError::Settings(
                "nobody could sign in: turn password on or configure oidc".into(),
            ));
        }
        let public_url = settings
            .public_url
            .as_deref()
            .map(Url::parse)
            .transpose()
            .map_err(|error| AuthError::Settings(format!("public_url: {error}")))?;
        let oidc = match (settings.oidc, &public_url) {
            (None, _) => None,
            (Some(oidc), Some(public_url)) => Some(Oidc::new(oidc, public_url, secrets.clone())?),
            (Some(_), None) => {
                return Err(AuthError::Settings(
                    "oidc needs public_url, to build its redirect URL".into(),
                ));
            }
        };
        let mcp_login = public_url.as_ref().map(McpLogin::new).transpose()?;
        Ok(Self {
            inner: Arc::new(Inner {
                store,
                bus,
                secrets,
                session_days: settings.session_days,
                token_days: settings.token_days,
                key: OnceLock::new(),
                password: settings.password,
                oidc,
                mcp_login,
                clock,
                hashing: Semaphore::new(CONCURRENT_HASHES),
            }),
        })
    }

    pub(crate) fn store(&self) -> &Store {
        &self.inner.store
    }

    pub(crate) fn bus(&self) -> &EventBus {
        &self.inner.bus
    }

    pub(crate) fn oidc(&self) -> Option<&Oidc> {
        self.inner.oidc.as_ref()
    }

    pub(crate) fn mcp_login(&self) -> Option<&McpLogin> {
        self.inner.mcp_login.as_ref()
    }

    pub(crate) fn now(&self) -> i64 {
        (self.inner.clock)()
    }

    /// Whether email and password sign-in is on.
    pub(crate) fn password(&self) -> bool {
        self.inner.password
    }

    /// Reads the signing key, or makes it. `serve` calls this before it binds.
    pub async fn load_key(&self) -> Result<(), AuthError> {
        let secrets = self.inner.secrets.clone();
        let key =
            tokio::task::spawn_blocking(move || SigningKey::load_or_create(&secrets)).await??;
        // A second load reads the same file: keeping the first loses nothing.
        let _ = self.inner.key.set(key);
        Ok(())
    }

    fn key(&self) -> Result<&SigningKey, AuthError> {
        self.inner.key.get().ok_or(AuthError::NoKey)
    }

    /// Exactly while no user exists.
    pub async fn setup_needed(&self) -> Result<bool, StoreError> {
        let any = self
            .store()
            .call(|connection| user::any(connection))
            .await?;
        Ok(!any)
    }

    /// Who a bearer Session or Token signs in as; `None` if it is neither, or revoked or
    /// expired.
    pub async fn verify(&self, value: &TokenValue) -> Result<Option<Caller>, AuthError> {
        if let Some(claims) = self.session(value).await? {
            return Ok(Some(Caller::User(claims.sub)));
        }
        Ok(self.token(value).await?.map(|claims| Caller::Token {
            user: claims.sub,
            token: claims.jti,
        }))
    }

    /// A Session's claims, unless it is forged, expired or ended early. A Token is not one.
    pub(crate) async fn session(
        &self,
        value: &TokenValue,
    ) -> Result<Option<SessionClaims>, AuthError> {
        let Some(claims) = self
            .key()?
            .read::<SessionClaims>(value.expose(), self.now())
        else {
            return Ok(None);
        };
        let live = self
            .store()
            .call(move |connection| Ok((!session::ended(connection, &claims)?).then_some(claims)))
            .await?;
        Ok(live)
    }

    /// A Token's claims, if it was issued here for the MCP endpoint at `public_url` and is
    /// still recorded. A Session is not one.
    pub(crate) async fn token(&self, value: &TokenValue) -> Result<Option<TokenClaims>, AuthError> {
        let Some(login) = self.mcp_login() else {
            return Ok(None);
        };
        let Some(claims) = self
            .key()?
            .read::<TokenClaims>(value.expose(), self.now())
            .filter(|claims| claims.iss == login.issuer() && claims.aud == login.resource())
        else {
            return Ok(None);
        };
        let live = self
            .store()
            .call(move |connection| Ok(token::live(connection, &claims)?.then_some(claims)))
            .await?;
        Ok(live)
    }

    /// The user a Session signs in as.
    pub(crate) async fn session_user(&self, value: &TokenValue) -> Result<Option<User>, AuthError> {
        let Some(claims) = self.session(value).await? else {
            return Ok(None);
        };
        Ok(Some(
            self.store()
                .call(move |connection| user::by_id(connection, &claims.sub))
                .await?,
        ))
    }

    /// A new Session if the email and password match. Always `None` with password sign-in
    /// off.
    pub async fn sign_in(
        &self,
        email: Email,
        password: String,
    ) -> Result<Option<TokenValue>, AuthError> {
        if !self.password() {
            return Ok(None);
        }
        let stored = self
            .store()
            .call(move |connection| user::password(connection, &email))
            .await?;
        let (user_id, hash) = match stored {
            Some(stored) => (Some(stored.user_id), stored.hash),
            None => (None, None),
        };
        let matches = self
            .hashing(move || password::verify(&password, hash.as_deref()))
            .await?;
        match user_id {
            Some(user_id) if matches => Ok(Some(self.start_session(user_id).await?)),
            _ => Ok(None),
        }
    }

    /// Creates the first user and signs them in; `None` once any user exists. Without a
    /// display name they are called by their email's local part.
    pub async fn setup(
        &self,
        email: Email,
        display_name: Option<String>,
        password: String,
    ) -> Result<Option<TokenValue>, AuthError> {
        if !self.password() {
            return Err(AuthError::Refused(
                "password sign-in is off: sign in through the provider instead".into(),
            ));
        }
        if !self.setup_needed().await? {
            return Ok(None);
        }
        let hash = self.hash_password(password).await?;
        let display_name = display_name.unwrap_or_else(|| email.local_part().to_owned());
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
        Ok(Some(self.start_session(user.id).await?))
    }

    /// The OIDC user with this email, added on their first sign-in with the provider's name
    /// for them.
    pub(crate) async fn oidc_user(&self, vouched: Vouched) -> Result<UserId, AuthError> {
        let user = self
            .store()
            .call(move |connection| match user::find(connection, &vouched.email)? {
                Some(user) => Ok(user),
                None => {
                    tracing::info!(email = %vouched.email, "adding a user at their first OIDC sign-in");
                    user::add(
                        connection,
                        NewUser {
                            email: vouched.email,
                            display_name: vouched.name,
                            password_hash: None,
                        },
                    )
                }
            })
            .await?;
        Ok(user.id)
    }

    pub(crate) async fn hash_password(&self, password: String) -> Result<String, AuthError> {
        self.hashing(move || password::hash(&password))
            .await?
            .map_err(|error| AuthError::Hash(error.to_string()))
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

    /// A new Session's JWT. Revocations past their expiry go here, at sign-in.
    pub async fn start_session(&self, user_id: UserId) -> Result<TokenValue, AuthError> {
        let now = self.now();
        let jwt = self
            .key()?
            .mint(&SessionClaims::new(user_id, now, self.inner.session_days))?;
        self.store()
            .call(move |connection| session::forget_expired(connection, now))
            .await?;
        Ok(TokenValue::new(jwt))
    }

    /// A new Token's JWT for `user`, named for the agent, and its lifetime in seconds.
    pub(crate) async fn start_token(
        &self,
        user: UserId,
        name: String,
    ) -> Result<(TokenValue, i64), AuthError> {
        let login = self
            .mcp_login()
            .ok_or_else(|| AuthError::Settings("MCP login needs public_url".into()))?;
        let now = self.now();
        let lifetime = i64::from(self.inner.token_days) * DAY;
        let claims = TokenClaims {
            iss: login.issuer().to_owned(),
            aud: login.resource().to_owned(),
            sub: user,
            jti: TokenId::generate(),
            iat: now,
            exp: now + lifetime,
        };
        let jwt = self.key()?.mint(&claims)?;
        let logged = self
            .store()
            .call(move |connection| token::add(connection, &claims, &name))
            .await?;
        self.bus().publish(logged);
        Ok((TokenValue::new(jwt), lifetime))
    }

    /// Only a valid Session is recorded, so an anonymous caller cannot grow the list.
    pub async fn end_session(&self, value: &TokenValue) -> Result<(), AuthError> {
        let Some(claims) = self.session(value).await? else {
            return Ok(());
        };
        self.store()
            .call(move |connection| session::revoke(connection, &claims))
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
        let store = Store::new(dir.path().join("test.db"), &[TABLES]);
        let (_secrets, secrets) = bowerbird_secrets::testing::secrets();
        let auth = Auth::new(AuthSettings::default(), store, EventBus::default(), secrets).unwrap();
        auth.load_key().await.unwrap();
        auth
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

    #[tokio::test]
    async fn setup_makes_the_first_user_only() {
        let dir = tempfile::tempdir().unwrap();
        let auth = fresh(&dir).await;
        assert!(auth.setup_needed().await.unwrap(), "fresh");
        // Any password but an empty one: the operator's choice.
        auth.setup(email("Root@Root.local"), None, "root".into())
            .await
            .unwrap()
            .unwrap();
        assert!(!auth.setup_needed().await.unwrap(), "a user exists");
        let root = auth
            .sign_in(email("root@root.local"), "root".into())
            .await
            .unwrap();
        assert!(root.is_some(), "the email is normalised");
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
