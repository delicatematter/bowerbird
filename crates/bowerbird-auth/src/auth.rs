use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use bowerbird_core::id::UserId;
use bowerbird_core::{Caller, ErrorKind, OperationError};
use bowerbird_settings::Secret;
use bowerbird_store::{Store, StoreError};
use tokio::sync::Semaphore;
use url::Url;

use crate::auth_settings::{AuthSettings, SeedSettings};
use crate::oidc::Oidc;
use crate::session::{self, KeyError, SessionClaims, SigningKey};
use crate::user::{self, Email, NewUser, User};
use crate::value::{TOKEN_PREFIX, TokenValue, ValueHash};
use crate::{password, token};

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
    #[error("signing key {0}")]
    Key(#[from] KeyError),
    #[error("the signing key is not loaded")]
    NoKey,
    #[error("minting a Session: {0}")]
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

/// A presented credential, before it is verified.
#[derive(Debug, Clone)]
pub enum Credential {
    /// A JWT.
    Session(TokenValue),
    Token(TokenValue),
}

impl Credential {
    /// A Token's value carries its prefix; anything else is taken for a Session.
    pub fn bearer(value: &str) -> Self {
        let value = TokenValue::new(value);
        if value.is_token() {
            Self::Token(value)
        } else {
            Self::Session(value)
        }
    }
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
    /// Loaded by `serve` alone: no other command mints or checks a Session.
    key: OnceLock<SigningKey>,
    password: bool,
    oidc: Option<Oidc>,
    seed: Option<Seed>,
    // Each Argon2 run holds 19 MiB and a blocking thread, and sign-in is unauthenticated: a
    // burst would exhaust memory and starve the store's blocking calls. Excess waits here.
    hashing: Semaphore,
}

/// Users, revoked Sessions and Tokens.
pub const MIGRATIONS: bowerbird_store::Migrations = bowerbird_store::Migrations {
    area: "auth",
    steps: &[include_str!("../migrations/0001_auth.sql")],
};

const CONCURRENT_HASHES: usize = 2;
const SEED_TOKEN: &str = "seed";

#[derive(Debug, Clone)]
struct Seed {
    /// `None`: the Token belongs to nobody and signs in as [`Caller::Seed`].
    user: Option<SeedUser>,
    token: Option<ValueHash>,
}

#[derive(Debug, Clone)]
struct SeedUser {
    email: Email,
    display_name: Option<String>,
    password: Option<Secret>,
}

impl Seed {
    fn new(settings: SeedSettings) -> Result<Self, AuthError> {
        let token = settings.token.map(|token| TokenValue::new(token.expose()));
        if token.as_ref().is_some_and(|token| !token.is_token()) {
            return Err(AuthError::Settings(format!(
                "seed.token must start with {TOKEN_PREFIX}"
            )));
        }
        let user = match settings.email {
            Some(email) => Some(SeedUser {
                email: email
                    .parse()
                    .map_err(|error| AuthError::Settings(format!("seed.email: {error}")))?,
                display_name: settings.display_name,
                password: settings.password,
            }),
            None if settings.password.is_some() || settings.display_name.is_some() => {
                return Err(AuthError::Settings(
                    "seed.password and seed.display_name need seed.email".into(),
                ));
            }
            None if token.is_none() => {
                return Err(AuthError::Settings(
                    "seed needs an email, a token or both".into(),
                ));
            }
            None => None,
        };
        Ok(Self {
            user,
            token: token.map(|token| token.hash()),
        })
    }

    /// The Token that belongs to nobody, kept in memory only.
    fn unowned_token(&self) -> Option<&ValueHash> {
        self.token.as_ref().filter(|_| self.user.is_none())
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
                key: OnceLock::new(),
                password: settings.password,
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

    /// The signing key, beside the database as the Schedules' lock files are.
    pub fn key_path(&self) -> PathBuf {
        let mut path = self.store().path().to_owned().into_os_string();
        path.push("-session.key");
        path.into()
    }

    /// Reads the signing key, or makes it. `serve` calls this before it binds.
    pub async fn load_key(&self) -> Result<(), AuthError> {
        let path = self.key_path();
        let key = tokio::task::spawn_blocking(move || SigningKey::load_or_create(&path)).await??;
        // A second load reads the same file: keeping the first loses nothing.
        let _ = self.inner.key.set(key);
        Ok(())
    }

    fn key(&self) -> Result<&SigningKey, AuthError> {
        self.inner.key.get().ok_or(AuthError::NoKey)
    }

    /// Exactly while no user exists. Tokens, the seed's included, are not users.
    pub async fn setup_needed(&self) -> Result<bool, StoreError> {
        let any = self
            .store()
            .call(|connection| user::any(connection))
            .await?;
        Ok(!any)
    }

    /// Who the credential signs in as; `None` if it is unknown, revoked or expired.
    pub async fn verify(&self, credential: &Credential) -> Result<Option<Caller>, AuthError> {
        Ok(match credential {
            Credential::Session(value) => self
                .session(value)
                .await?
                .map(|claims| Caller::User(claims.sub)),
            Credential::Token(value) => {
                let hash = value.hash();
                let seed = self.inner.seed.as_ref().and_then(Seed::unowned_token);
                if seed == Some(&hash) {
                    return Ok(Some(Caller::Seed));
                }
                self.store()
                    .call(move |connection| token::verify(connection, &hash))
                    .await?
                    .map(|(user, token)| Caller::Token { user, token })
            }
        })
    }

    /// A Session's claims, unless it is forged, expired or ended early.
    async fn session(&self, value: &TokenValue) -> Result<Option<SessionClaims>, AuthError> {
        let Some(claims) = self.key()?.read(value.expose(), session::now()) else {
            return Ok(None);
        };
        let live = self
            .store()
            .call(move |connection| Ok((!session::ended(connection, &claims)?).then_some(claims)))
            .await?;
        Ok(live)
    }

    /// The user a credential signs in as, if it is a User's.
    pub(crate) async fn user(&self, credential: &Credential) -> Result<Option<User>, AuthError> {
        let Some(user_id) = self
            .verify(credential)
            .await?
            .and_then(|caller| caller.user_id().cloned())
        else {
            return Ok(None);
        };
        Ok(Some(
            self.store()
                .call(move |connection| user::by_id(connection, &user_id))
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
        Ok(user.id)
    }

    /// Makes sure of `auth.seed`: its user, password and Token. A Token without a user is
    /// held in memory only.
    pub async fn seed(&self) -> Result<(), AuthError> {
        let Some(Seed {
            user: Some(seed),
            token,
        }) = self.inner.seed.clone()
        else {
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
                if let Some(token) = token {
                    token::put(connection, &user_id, SEED_TOKEN, &token)?;
                }
                Ok(())
            })
            .await?;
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

    /// A new Session's JWT. Revocations past their expiry go here, at sign-in.
    pub async fn start_session(&self, user_id: UserId) -> Result<TokenValue, AuthError> {
        let now = session::now();
        let jwt = self
            .key()?
            .mint(&SessionClaims::new(user_id, now, self.inner.session_days))?;
        self.store()
            .call(move |connection| session::forget_expired(connection, now))
            .await?;
        Ok(TokenValue::new(jwt))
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

    async fn with(dir: &tempfile::TempDir, settings: AuthSettings) -> Auth {
        let store = Store::new(dir.path().join("test.db"), &[MIGRATIONS]);
        let auth = Auth::new(settings, store).unwrap();
        auth.load_key().await.unwrap();
        auth
    }

    async fn fresh(dir: &tempfile::TempDir) -> Auth {
        with(dir, AuthSettings::default()).await
    }

    async fn auth(dir: &tempfile::TempDir) -> (Auth, UserId) {
        let auth = fresh(dir).await;
        let value = auth
            .setup(email("ada@example.com"), None, "correct horse".into())
            .await
            .unwrap()
            .unwrap();
        let caller = auth.verify(&Credential::Session(value)).await.unwrap();
        let Some(Caller::User(user)) = caller else {
            panic!("setup signs in a user: {caller:?}");
        };
        (auth, user)
    }

    fn signed_in(user: &UserId) -> Option<Caller> {
        Some(Caller::User(user.clone()))
    }

    /// `Secret` has no constructor outside settings loading.
    fn secret(path: &std::path::Path, value: &str) -> Secret {
        std::fs::write(path, value).unwrap();
        serde_json::from_value(serde_json::json!({"file": path})).unwrap()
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
    async fn a_seeded_user_needs_no_setup_and_a_seeded_token_alone_does() {
        let dir = tempfile::tempdir().unwrap();
        let token = secret(&dir.path().join("token"), "bbt_seed-test");
        let alone = SeedSettings {
            email: None,
            display_name: None,
            password: None,
            token: Some(token.clone()),
        };
        let auth = with(
            &dir,
            AuthSettings {
                seed: Some(alone),
                ..AuthSettings::default()
            },
        )
        .await;
        auth.seed().await.unwrap();
        assert!(auth.setup_needed().await.unwrap(), "a Token is not a user");
        let presented = Credential::Token(TokenValue::new("bbt_seed-test"));
        assert_eq!(auth.verify(&presented).await.unwrap(), Some(Caller::Seed));
        let other = Credential::Token(TokenValue::new("bbt_other"));
        assert_eq!(auth.verify(&other).await.unwrap(), None);

        let seeded = tempfile::tempdir().unwrap();
        let user = SeedSettings {
            email: Some("test@example.com".into()),
            display_name: None,
            password: None,
            token: Some(token),
        };
        let auth = with(
            &seeded,
            AuthSettings {
                seed: Some(user),
                ..AuthSettings::default()
            },
        )
        .await;
        auth.seed().await.unwrap();
        assert!(!auth.setup_needed().await.unwrap());
        assert!(
            matches!(
                auth.verify(&presented).await.unwrap(),
                Some(Caller::Token { .. })
            ),
            "a seeded user owns the Token"
        );
    }

    #[tokio::test]
    async fn sign_in_needs_the_right_password_and_a_session_is_no_token() {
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
        let session = Credential::Session(value);
        assert_eq!(auth.verify(&session).await.unwrap(), signed_in(&ada));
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
        assert_eq!(
            auth.verify(&credential).await.unwrap(),
            Some(Caller::Token {
                user: ada.clone(),
                token: added.id.clone(),
            }),
            "an agent, named by its Token"
        );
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
            auth.setup_needed().await.unwrap(),
            "with no user left, setup shows again"
        );
    }
}
