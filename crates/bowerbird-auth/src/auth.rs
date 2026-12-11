use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bowerbird_core::id::UserId;
use bowerbird_core::{ErrorKind, OperationError};
use bowerbird_store::{Store, StoreError};
use tokio::sync::Semaphore;
use url::Url;

use crate::auth_settings::AuthSettings;
use crate::oidc::Oidc;
use crate::token::Token;
use crate::{api_token, password, session, user};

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
    #[error("auth task: {0}")]
    Task(#[from] tokio::task::JoinError),
}

impl From<AuthError> for OperationError {
    fn from(error: AuthError) -> Self {
        match error {
            AuthError::Store(error) => error.into(),
            AuthError::Oidc(_) => Self::new(ErrorKind::Unavailable, error.to_string()),
            _ => Self::new(ErrorKind::Internal, error.to_string()),
        }
    }
}

/// A presented credential, before it is verified.
#[derive(Debug, Clone)]
pub enum Credential {
    Session(Token),
    ApiToken(Token),
}

/// Users, sessions and API tokens over the store. Cheap to clone.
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
    oidc: Option<Oidc>,
    allow_anonymous: bool,
    // Only ever goes from false to true: removing the last user must not reopen the server.
    configured: AtomicBool,
    // Each Argon2 run holds 19 MiB and a blocking thread, and /login is unauthenticated: a
    // burst would exhaust memory and starve the store's blocking calls. Excess waits here.
    hashing: Semaphore,
}

/// Users, sessions and API tokens.
pub const MIGRATIONS: bowerbird_store::Migrations = bowerbird_store::Migrations {
    area: "auth",
    steps: &[include_str!("../migrations/0001_auth.sql")],
};

const CONCURRENT_HASHES: usize = 2;

impl Auth {
    pub fn new(settings: AuthSettings, store: Store) -> Result<Self, AuthError> {
        if settings.session_days == 0 {
            return Err(AuthError::Settings(
                "session_days must be at least 1".into(),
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
                configured: AtomicBool::new(oidc.is_some()),
                oidc,
                allow_anonymous: settings.allow_anonymous,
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

    pub(crate) fn session_days(&self) -> u32 {
        self.inner.session_days
    }

    pub(crate) fn secure_cookies(&self) -> bool {
        self.inner.secure_cookies
    }

    /// `auth.allow_anonymous`: HTTP callers without credentials are `Anonymous` even once
    /// auth is configured, and `serve` may bind any address.
    pub fn allow_anonymous(&self) -> bool {
        self.inner.allow_anonymous
    }

    /// The host of `public_url`.
    pub fn public_host(&self) -> Option<&str> {
        self.inner.public_host.as_deref()
    }

    /// Whether anyone can sign in: a user exists or OIDC is set. Until then HTTP callers
    /// without credentials are `Anonymous`, and `serve` binds loopback only unless
    /// `allow_anonymous`.
    pub async fn configured(&self) -> Result<bool, StoreError> {
        if self.inner.configured.load(Ordering::Relaxed) {
            return Ok(true);
        }
        let any = self
            .store()
            .call(|connection| user::any(connection))
            .await?;
        if any {
            self.mark_configured();
        }
        Ok(any)
    }

    pub(crate) fn mark_configured(&self) {
        self.inner.configured.store(true, Ordering::Relaxed);
    }

    /// The user the credential signs in as; `None` if it is unknown, revoked or expired.
    pub async fn verify(&self, credential: &Credential) -> Result<Option<UserId>, StoreError> {
        match credential {
            Credential::Session(token) => {
                let hash = token.hash();
                self.store()
                    .call(move |connection| session::verify(connection, &hash))
                    .await
            }
            Credential::ApiToken(token) if token.is_api_token() => {
                let hash = token.hash();
                self.store()
                    .call(move |connection| api_token::verify(connection, &hash))
                    .await
            }
            Credential::ApiToken(_) => Ok(None),
        }
    }

    /// A new session token if the name and password match.
    pub async fn sign_in(
        &self,
        name: String,
        password: String,
    ) -> Result<Option<Token>, AuthError> {
        let stored = self
            .store()
            .call(move |connection| user::password(connection, &name))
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

    pub async fn start_session(&self, user_id: UserId) -> Result<Token, AuthError> {
        let token = Token::session()?;
        let hash = token.hash();
        let days = self.session_days();
        self.store()
            .call(move |connection| session::start(connection, &hash, &user_id, days))
            .await?;
        Ok(token)
    }

    pub async fn end_session(&self, token: &Token) -> Result<(), StoreError> {
        let hash = token.hash();
        self.store()
            .call(move |connection| session::end(connection, &hash))
            .await
    }
}

#[cfg(test)]
mod tests {
    use bowerbird_store::StoreSettings;

    use super::*;
    use crate::user::NewUser;

    async fn auth(dir: &tempfile::TempDir) -> (Auth, UserId) {
        let store = Store::new(
            StoreSettings {
                path: dir.path().join("test.db"),
            },
            &[MIGRATIONS],
        );
        let auth = Auth::new(AuthSettings::default(), store).unwrap();
        let hash = password::hash("correct horse").unwrap();
        let user = auth
            .store()
            .call(move |connection| {
                user::add(
                    connection,
                    NewUser {
                        name: "ada".into(),
                        password_hash: Some(hash),
                        oidc_subject: None,
                    },
                )
            })
            .await
            .unwrap();
        (auth, user.id)
    }

    #[tokio::test]
    async fn sessions_verify_until_ended_or_expired() {
        let dir = tempfile::tempdir().unwrap();
        let (auth, ada) = auth(&dir).await;
        assert!(auth.configured().await.unwrap(), "a user exists");

        let wrong = auth.sign_in("ada".into(), "wrong horse".into()).await;
        assert!(wrong.unwrap().is_none(), "wrong password signs nobody in");
        let unknown = auth.sign_in("bob".into(), "correct horse".into()).await;
        assert!(unknown.unwrap().is_none(), "unknown user signs nobody in");

        let token = auth
            .sign_in("ada".into(), "correct horse".into())
            .await
            .unwrap()
            .unwrap();
        let session = Credential::Session(token.clone());
        assert_eq!(auth.verify(&session).await.unwrap(), Some(ada.clone()));
        let forged = Credential::Session(Token::session().unwrap());
        assert_eq!(auth.verify(&forged).await.unwrap(), None);
        // A session token is not an API token, even though both are random strings.
        let crossed = Credential::ApiToken(token.clone());
        assert_eq!(auth.verify(&crossed).await.unwrap(), None);

        auth.end_session(&token).await.unwrap();
        assert_eq!(auth.verify(&session).await.unwrap(), None);

        let expired = Token::session().unwrap();
        let hash = expired.hash();
        auth.store()
            .call(move |connection| {
                connection.execute(
                    "INSERT INTO session (token_hash, user_id, expires_at)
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
    async fn api_tokens_verify_until_removed() {
        let dir = tempfile::tempdir().unwrap();
        let (auth, ada) = auth(&dir).await;
        let token = Token::api_token().unwrap();
        let hash = token.hash();
        let user_id = ada.clone();
        let added = auth
            .store()
            .call(move |connection| api_token::add(connection, &user_id, "agent", &hash))
            .await
            .unwrap();
        let credential = Credential::ApiToken(token.clone());
        assert_eq!(auth.verify(&credential).await.unwrap(), Some(ada));
        let as_session = Credential::Session(token);
        assert_eq!(auth.verify(&as_session).await.unwrap(), None);

        auth.store()
            .call(move |connection| api_token::remove(connection, &added.id))
            .await
            .unwrap();
        assert_eq!(auth.verify(&credential).await.unwrap(), None);
    }

    #[tokio::test]
    async fn removing_a_user_revokes_its_credentials() {
        let dir = tempfile::tempdir().unwrap();
        let (auth, ada) = auth(&dir).await;
        assert!(auth.configured().await.unwrap(), "a user exists");
        let session = Credential::Session(auth.start_session(ada.clone()).await.unwrap());
        let token = Token::api_token().unwrap();
        let hash = token.hash();
        auth.store()
            .call(move |connection| {
                api_token::add(connection, &ada, "agent", &hash)?;
                user::remove(connection, "ada")
            })
            .await
            .unwrap();
        assert_eq!(auth.verify(&session).await.unwrap(), None);
        let token = Credential::ApiToken(token);
        assert_eq!(auth.verify(&token).await.unwrap(), None);
        assert!(
            auth.configured().await.unwrap(),
            "removing the last user keeps auth on"
        );
    }
}
