use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bowerbird_core::id::UserId;
use bowerbird_core::{ErrorKind, OperationError};
use bowerbird_settings::Secret;
use bowerbird_store::{Store, StoreError};
use tokio::sync::Semaphore;
use url::Url;

use crate::auth_settings::{AuthSettings, SeedSettings};
use crate::oidc::Oidc;
use crate::user::{self, Email, NewUser, User};
use crate::value::{TOKEN_PREFIX, TokenValue, ValueHash};
use crate::{password, session, token};

#[derive(Debug, thiserror::Error)]
pub enum AuthError {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error("auth settings: {0}")]
    Settings(String),
    #[error("generating a token: {0}")]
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

/// A presented credential, before it is verified.
#[derive(Debug, Clone)]
pub enum Credential {
    Session(TokenValue),
    Token(TokenValue),
}

/// Users, Sessions and Tokens over the store. Cheap to clone.
#[derive(Debug, Clone)]
pub struct Auth {
    inner: Arc<Inner>,
}

#[derive(Debug)]
struct Inner {
    store: Store,
    session_days: u32,
    secure_cookies: bool,
    public_host: Option<String>,
    password: bool,
    oidc: Option<Oidc>,
    seed: Option<Seed>,
    // Only ever goes from false to true: removing the last user must not reopen setup.
    configured: AtomicBool,
    // Each Argon2 run holds 19 MiB and a blocking thread, and sign-in is unauthenticated: a
    // burst would exhaust memory and starve the store's blocking calls. Excess waits here.
    hashing: Semaphore,
}

/// Users, Sessions and Tokens.
pub const MIGRATIONS: bowerbird_store::Migrations = bowerbird_store::Migrations {
    area: "auth",
    steps: &[include_str!("../migrations/0001_auth.sql")],
};

const CONCURRENT_HASHES: usize = 2;
const SEED_TOKEN: &str = "seed";

#[derive(Debug, Clone)]
struct Seed {
    email: Email,
    display_name: Option<String>,
    password: Option<Secret>,
    token: Option<ValueHash>,
}

impl Seed {
    fn new(settings: SeedSettings) -> Result<Self, AuthError> {
        let email = settings
            .email
            .parse()
            .map_err(|error| AuthError::Settings(format!("seed.email: {error}")))?;
        let token = settings.token.map(|token| TokenValue::new(token.expose()));
        if token.as_ref().is_some_and(|token| !token.is_token()) {
            return Err(AuthError::Settings(format!(
                "seed.token must start with {TOKEN_PREFIX}"
            )));
        }
        Ok(Self {
            email,
            display_name: settings.display_name,
            password: settings.password,
            token: token.map(|token| token.hash()),
        })
    }
}

impl Auth {
    pub fn new(settings: AuthSettings, store: Store) -> Result<Self, AuthError> {
        if settings.session_days == 0 {
            return Err(AuthError::Settings(
                "session_days must be at least 1".into(),
            ));
        }
        if !settings.password && settings.oidc.is_none() {
            return Err(AuthError::Settings(
                "nobody could sign in: turn password on or configure oidc".into(),
            ));
        }
        let seed = settings.seed.map(Seed::new).transpose()?;
        let public_url = settings
            .public_url
            .as_deref()
            .map(Url::parse)
            .transpose()
            .map_err(|error| AuthError::Settings(format!("public_url: {error}")))?;
        let oidc = match (settings.oidc, &public_url) {
            (None, _) => None,
            (Some(oidc), Some(public_url)) => Some(Oidc::new(oidc, public_url)?),
            (Some(_), None) => {
                return Err(AuthError::Settings(
                    "oidc needs public_url, to build its redirect URL".into(),
                ));
            }
        };
        Ok(Self {
            inner: Arc::new(Inner {
                store,
                session_days: settings.session_days,
                secure_cookies: public_url
                    .as_ref()
                    .is_some_and(|url| url.scheme() == "https"),
                public_host: public_url.and_then(|url| url.host_str().map(str::to_owned)),
                password: settings.password,
                configured: AtomicBool::new(oidc.is_some()),
                oidc,
                seed,
                hashing: Semaphore::new(CONCURRENT_HASHES),
            }),
        })
    }

    pub(crate) fn store(&self) -> &Store {
        &self.inner.store
    }

    pub(crate) fn oidc(&self) -> Option<&Oidc> {
        self.inner.oidc.as_ref()
    }

    /// Whether email and password sign-in is on.
    pub(crate) fn password(&self) -> bool {
        self.inner.password
    }

    pub(crate) fn session_days(&self) -> u32 {
        self.inner.session_days
    }

    pub(crate) fn secure_cookies(&self) -> bool {
        self.inner.secure_cookies
    }

    /// The host of `public_url`.
    pub fn public_host(&self) -> Option<&str> {
        self.inner.public_host.as_deref()
    }

    /// No user exists and OIDC is off, so nobody could sign in: until setup creates the
    /// first user, it is the only thing that works over HTTP.
    pub async fn setup_needed(&self) -> Result<bool, StoreError> {
        if self.inner.configured.load(Ordering::Relaxed) {
            return Ok(false);
        }
        let any = self
            .store()
            .call(|connection| user::any(connection))
            .await?;
        if any {
            self.mark_configured();
        }
        Ok(!any)
    }

    pub(crate) fn mark_configured(&self) {
        self.inner.configured.store(true, Ordering::Relaxed);
    }

    /// The user the credential signs in as; `None` if it is unknown, revoked or expired.
    pub async fn verify(&self, credential: &Credential) -> Result<Option<UserId>, StoreError> {
        match credential {
            Credential::Session(value) => {
                let hash = value.hash();
                self.store()
                    .call(move |connection| session::verify(connection, &hash))
                    .await
            }
            Credential::Token(value) if value.is_token() => {
                let hash = value.hash();
                self.store()
                    .call(move |connection| token::verify(connection, &hash))
                    .await
            }
            Credential::Token(_) => Ok(None),
        }
    }

    pub(crate) async fn user(&self, user_id: UserId) -> Result<User, StoreError> {
        self.store()
            .call(move |connection| user::by_id(connection, &user_id))
            .await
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

    /// Creates the first user and signs them in; `None` once any user exists.
    pub async fn setup(
        &self,
        email: Email,
        display_name: String,
        password: String,
    ) -> Result<Option<TokenValue>, AuthError> {
        if !self.setup_needed().await? {
            return Ok(None);
        }
        let hash = self.hash_password(password).await?;
        // Checked again inside the one store call: two people racing to set up get one user.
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
        self.mark_configured();
        Ok(Some(self.start_session(user.id).await?))
    }

    /// The OIDC user with this email, added on their first sign-in.
    pub(crate) async fn oidc_user(&self, email: Email) -> Result<UserId, AuthError> {
        let user = self
            .store()
            .call(move |connection| match user::find(connection, &email)? {
                Some(user) => Ok(user),
                None => {
                    tracing::info!(%email, "adding a user at their first OIDC sign-in");
                    user::add(
                        connection,
                        NewUser {
                            email,
                            display_name: None,
                            password_hash: None,
                        },
                    )
                }
            })
            .await?;
        self.mark_configured();
        Ok(user.id)
    }

    /// Makes sure of `auth.seed`: its user, password and Token.
    pub async fn seed(&self) -> Result<(), AuthError> {
        let Some(seed) = self.inner.seed.clone() else {
            return Ok(());
        };
        let hash = match &seed.password {
            Some(password) => Some(self.hash_password(password.expose().to_owned()).await?),
            None => None,
        };
        self.store()
            .call(move |connection| {
                let user_id = match user::find(connection, &seed.email)? {
                    Some(user) => user.id,
                    None => {
                        let new = NewUser {
                            email: seed.email,
                            display_name: seed.display_name,
                            password_hash: None,
                        };
                        user::add(connection, new)?.id
                    }
                };
                if let Some(hash) = hash {
                    user::keep_sessions_set_password(connection, &user_id, &hash)?;
                }
                if let Some(token) = seed.token {
                    token::put(connection, &user_id, SEED_TOKEN, &token)?;
                }
                Ok(())
            })
            .await?;
        self.mark_configured();
        Ok(())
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

    pub async fn start_session(&self, user_id: UserId) -> Result<TokenValue, AuthError> {
        let value = TokenValue::session()?;
        let hash = value.hash();
        let days = self.session_days();
        self.store()
            .call(move |connection| session::start(connection, &hash, &user_id, days))
            .await?;
        Ok(value)
    }

    pub async fn end_session(&self, value: &TokenValue) -> Result<(), StoreError> {
        let hash = value.hash();
        self.store()
            .call(move |connection| session::end(connection, &hash))
            .await
    }
}

#[cfg(test)]
mod tests {
    use bowerbird_store::StoreSettings;

    use super::*;

    fn email(text: &str) -> Email {
        text.parse().unwrap()
    }

    fn fresh(dir: &tempfile::TempDir) -> Auth {
        let store = Store::new(
            StoreSettings {
                path: dir.path().join("test.db"),
            },
            &[MIGRATIONS],
        );
        Auth::new(AuthSettings::default(), store).unwrap()
    }

    async fn auth(dir: &tempfile::TempDir) -> (Auth, UserId) {
        let auth = fresh(dir);
        let value = auth
            .setup(
                email("ada@example.com"),
                "Ada".into(),
                "correct horse".into(),
            )
            .await
            .unwrap()
            .unwrap();
        let user = auth
            .verify(&Credential::Session(value))
            .await
            .unwrap()
            .unwrap();
        (auth, user)
    }

    #[tokio::test]
    async fn setup_makes_the_first_user_only() {
        let dir = tempfile::tempdir().unwrap();
        let auth = fresh(&dir);
        assert!(auth.setup_needed().await.unwrap(), "fresh");
        auth.setup(
            email("ada@example.com"),
            "Ada".into(),
            "correct horse".into(),
        )
        .await
        .unwrap()
        .unwrap();
        assert!(!auth.setup_needed().await.unwrap(), "a user exists");
        let again = auth
            .setup(
                email("eve@example.com"),
                "Eve".into(),
                "correct horse".into(),
            )
            .await
            .unwrap();
        assert!(again.is_none(), "setup runs once");
    }

    #[tokio::test]
    async fn sessions_verify_until_ended_or_expired() {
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
        let session = Credential::Session(value.clone());
        assert_eq!(auth.verify(&session).await.unwrap(), Some(ada.clone()));
        let forged = Credential::Session(TokenValue::session().unwrap());
        assert_eq!(auth.verify(&forged).await.unwrap(), None);
        // A Session's value is not a Token's, even though both are random strings.
        let crossed = Credential::Token(value.clone());
        assert_eq!(auth.verify(&crossed).await.unwrap(), None);

        auth.end_session(&value).await.unwrap();
        assert_eq!(auth.verify(&session).await.unwrap(), None);

        let expired = TokenValue::session().unwrap();
        let hash = expired.hash();
        auth.store()
            .call(move |connection| {
                connection.execute(
                    "INSERT INTO session (value_hash, user_id, expires_at)
                     VALUES (?1, ?2, '2000-01-01T00:00:00Z')",
                    (hash.as_str(), &ada),
                )?;
                Ok(())
            })
            .await
            .unwrap();
        let expired = Credential::Session(expired);
        assert_eq!(auth.verify(&expired).await.unwrap(), None);
    }

    #[tokio::test]
    async fn tokens_verify_until_removed() {
        let dir = tempfile::tempdir().unwrap();
        let (auth, ada) = auth(&dir).await;
        let value = TokenValue::token().unwrap();
        let hash = value.hash();
        let user_id = ada.clone();
        let added = auth
            .store()
            .call(move |connection| token::add(connection, &user_id, "agent", &hash))
            .await
            .unwrap();
        let credential = Credential::Token(value.clone());
        assert_eq!(auth.verify(&credential).await.unwrap(), Some(ada));
        let as_session = Credential::Session(value);
        assert_eq!(auth.verify(&as_session).await.unwrap(), None);

        auth.store()
            .call(move |connection| token::remove(connection, &added.id))
            .await
            .unwrap();
        assert_eq!(auth.verify(&credential).await.unwrap(), None);
    }

    #[tokio::test]
    async fn removing_a_user_revokes_its_credentials() {
        let dir = tempfile::tempdir().unwrap();
        let (auth, ada) = auth(&dir).await;
        let session = Credential::Session(auth.start_session(ada.clone()).await.unwrap());
        let value = TokenValue::token().unwrap();
        let hash = value.hash();
        auth.store()
            .call(move |connection| {
                token::add(connection, &ada, "agent", &hash)?;
                user::remove(connection, &"ada@example.com".parse().unwrap())
            })
            .await
            .unwrap();
        assert_eq!(auth.verify(&session).await.unwrap(), None);
        let token = Credential::Token(value);
        assert_eq!(auth.verify(&token).await.unwrap(), None);
        assert!(
            !auth.setup_needed().await.unwrap(),
            "removing the last user does not reopen setup"
        );
    }
}
