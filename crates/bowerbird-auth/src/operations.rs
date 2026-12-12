use bowerbird_core::id::{TokenId, UserId};
use bowerbird_core::{
    CallContext, Caller, ErrorKind, NoInput, Operation, OperationError, Registry, RegistryError,
};
use bowerbird_store::StoreError;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::auth::{Auth, AuthError};
use crate::token::{self, Token};
use crate::user::{self, Email, NewUser, User};
use crate::value::TokenValue;

pub fn register(registry: &mut Registry, auth: &Auth) -> Result<(), RegistryError> {
    registry
        .register(UserAdd { auth: auth.clone() })?
        .register(UserList { auth: auth.clone() })?
        .register(UserSet { auth: auth.clone() })?
        .register(UserRemove { auth: auth.clone() })?
        .register(TokenAdd { auth: auth.clone() })?
        .register(TokenList { auth: auth.clone() })?
        .register(TokenRemove { auth: auth.clone() })?;
    Ok(())
}

/// Managing credentials needs someone accountable: never a Webhook.
fn require_signed_in(context: &CallContext) -> Result<(), OperationError> {
    match context.caller {
        Caller::Local | Caller::User(_) | Caller::Token { .. } | Caller::Seed => Ok(()),
        Caller::Webhook { .. } => Err(OperationError::new(
            ErrorKind::Unauthenticated,
            "managing users and Tokens needs a signed-in caller",
        )),
    }
}

/// The user an operation is about: the one named, else the caller.
enum Subject {
    Email(Email),
    Id(UserId),
}

impl Subject {
    fn of(email: Option<Email>, context: &CallContext) -> Result<Self, OperationError> {
        match (email, &context.caller) {
            (Some(email), _) => Ok(Self::Email(email)),
            (None, Caller::User(user_id) | Caller::Token { user: user_id, .. }) => {
                Ok(Self::Id(user_id.clone()))
            }
            (None, Caller::Local | Caller::Webhook { .. } | Caller::Seed) => {
                Err(OperationError::new(ErrorKind::InvalidInput, "which user?")
                    .with_hint("pass email"))
            }
        }
    }

    fn user_id(self, connection: &rusqlite::Connection) -> Result<UserId, StoreError> {
        match self {
            Self::Email(email) => Ok(user::get(connection, &email)?.id),
            Self::Id(user_id) => Ok(user_id),
        }
    }
}

fn conflict(error: StoreError, message: String) -> OperationError {
    match &error {
        StoreError::Sqlite(rusqlite::Error::SqliteFailure(failure, _))
            if failure.code == rusqlite::ErrorCode::ConstraintViolation =>
        {
            OperationError::new(ErrorKind::Conflict, message)
        }
        _ => error.into(),
    }
}

pub(crate) fn non_empty(field: &str, text: &str) -> Result<String, OperationError> {
    let text = text.trim();
    if text.is_empty() {
        return Err(OperationError::new(
            ErrorKind::InvalidInput,
            format!("{field} is empty"),
        ));
    }
    Ok(text.to_owned())
}

/// Any password but an empty one: how long is the project's call (#351).
pub(crate) fn password_given(password: &str) -> Result<(), OperationError> {
    if password.is_empty() {
        return Err(OperationError::new(
            ErrorKind::InvalidInput,
            "password is empty",
        ));
    }
    Ok(())
}

async fn hash(auth: &Auth, password: String) -> Result<String, OperationError> {
    password_given(&password)?;
    Ok(auth.hash_password(password).await?)
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UserAddInput {
    pub email: Email,
    /// Asked for at their first sign-in when left out.
    #[serde(default)]
    pub display_name: Option<String>,
    /// Any but empty. Without one the user signs in through OIDC only.
    #[serde(default)]
    #[schemars(extend("writeOnly" = true))]
    pub password: Option<String>,
}

pub struct UserAdd {
    auth: Auth,
}

impl Operation for UserAdd {
    const NAME: &'static str = "user_add";
    const DESCRIPTION: &'static str = "Add a user who signs in with their email, and a password \
        or OIDC. Users made by OIDC sign-in need no adding.";
    type Input = UserAddInput;
    type Output = User;

    async fn call(
        &self,
        context: CallContext,
        input: UserAddInput,
    ) -> Result<User, OperationError> {
        require_signed_in(&context)?;
        let display_name = input
            .display_name
            .map(|name| non_empty("display_name", &name))
            .transpose()?;
        let password_hash = match input.password {
            Some(password) => Some(hash(&self.auth, password).await?),
            None if self.auth.oidc().is_none() => {
                return Err(OperationError::new(
                    ErrorKind::InvalidInput,
                    "without a password or OIDC this user could never sign in",
                )
                .with_hint("give a password"));
            }
            None => None,
        };
        let message = format!("a user with email {} exists", input.email);
        let new = NewUser {
            email: input.email,
            display_name,
            password_hash,
        };
        let user = self
            .auth
            .store()
            .call(move |connection| user::add(connection, new))
            .await
            .map_err(|error| conflict(error, message))?;
        Ok(user)
    }
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct UserListOutput {
    pub users: Vec<User>,
}

pub struct UserList {
    auth: Auth,
}

impl Operation for UserList {
    const NAME: &'static str = "user_list";
    const DESCRIPTION: &'static str = "List users, oldest first.";
    const READ_ONLY: bool = true;
    type Input = NoInput;
    type Output = UserListOutput;

    async fn call(
        &self,
        context: CallContext,
        _: NoInput,
    ) -> Result<UserListOutput, OperationError> {
        require_signed_in(&context)?;
        let users = self
            .auth
            .store()
            .call(|connection| user::list(connection))
            .await?;
        Ok(UserListOutput { users })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UserSetInput {
    /// The user to change. Defaults to the caller; required from the CLI.
    #[serde(default)]
    pub email: Option<Email>,
    /// The name the web UI shows for the user.
    #[serde(default)]
    pub display_name: Option<String>,
    /// A new password, any but empty. Signs the user out everywhere.
    #[serde(default)]
    #[schemars(extend("writeOnly" = true))]
    pub password: Option<String>,
}

pub struct UserSet {
    auth: Auth,
}

impl Operation for UserSet {
    const NAME: &'static str = "user_set";
    const DESCRIPTION: &'static str = "Change a user's display name or password. On the host, \
        `bowerbird user-set --email <email> --password-stdin` resets a forgotten password.";
    type Input = UserSetInput;
    type Output = User;

    async fn call(
        &self,
        context: CallContext,
        input: UserSetInput,
    ) -> Result<User, OperationError> {
        require_signed_in(&context)?;
        let subject = Subject::of(input.email, &context)?;
        let display_name = input
            .display_name
            .map(|name| non_empty("display_name", &name))
            .transpose()?;
        let password_hash = match input.password {
            Some(password) => Some(hash(&self.auth, password).await?),
            None => None,
        };
        Ok(self
            .auth
            .store()
            .call(move |connection| {
                let user_id = subject.user_id(connection)?;
                if let Some(display_name) = display_name {
                    user::set_display_name(connection, &user_id, &display_name)?;
                }
                if let Some(hash) = password_hash {
                    user::set_password(connection, &user_id, &hash)?;
                }
                user::by_id(connection, &user_id)
            })
            .await?)
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UserRemoveInput {
    pub email: Email,
}

pub struct UserRemove {
    auth: Auth,
}

impl Operation for UserRemove {
    const NAME: &'static str = "user_remove";
    const DESCRIPTION: &'static str = "Remove a user with their Sessions and Tokens.";
    type Input = UserRemoveInput;
    type Output = User;

    async fn call(
        &self,
        context: CallContext,
        input: UserRemoveInput,
    ) -> Result<User, OperationError> {
        require_signed_in(&context)?;
        Ok(self
            .auth
            .store()
            .call(move |connection| user::remove(connection, &input.email))
            .await?)
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TokenAddInput {
    /// What the Token is for, e.g. the agent's name. Unique per user.
    pub name: String,
    /// The user it signs in as. Defaults to the caller; required from the CLI.
    #[serde(default)]
    pub user: Option<Email>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TokenAddOutput {
    pub token: Token,
    /// Send as `Authorization: Bearer <value>`, or as `BOWERBIRD_TOKEN` to the CLI's
    /// `--server`. Shown only this once; it cannot be recovered, only revoked and replaced.
    pub value: String,
}

pub struct TokenAdd {
    auth: Auth,
}

impl Operation for TokenAdd {
    const NAME: &'static str = "token_add";
    const DESCRIPTION: &'static str = "Create a Token, for agents and the CLI to call REST and \
        MCP as a user. Its value is in the output once and never again.";
    type Input = TokenAddInput;
    type Output = TokenAddOutput;

    async fn call(
        &self,
        context: CallContext,
        input: TokenAddInput,
    ) -> Result<TokenAddOutput, OperationError> {
        require_signed_in(&context)?;
        let name = non_empty("name", &input.name)?;
        let owner =
            Subject::of(input.user, &context).map_err(|error| error.with_hint("pass user"))?;
        let value = TokenValue::token().map_err(AuthError::from)?;
        let hash = value.hash();
        let message = format!("that user already has a Token named {name}");
        let token = self
            .auth
            .store()
            .call(move |connection| {
                let user_id = owner.user_id(connection)?;
                token::add(connection, &user_id, &name, &hash)
            })
            .await
            .map_err(|error| conflict(error, message))?;
        Ok(TokenAddOutput {
            token,
            value: value.into_exposed(),
        })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TokenListInput {
    /// Whose Tokens. Defaults to the caller's own; from the CLI or the seed Token, everyone's.
    #[serde(default)]
    pub user: Option<Email>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TokenListOutput {
    pub tokens: Vec<Token>,
}

pub struct TokenList {
    auth: Auth,
}

impl Operation for TokenList {
    const NAME: &'static str = "token_list";
    const DESCRIPTION: &'static str = "List Tokens, without their values.";
    const READ_ONLY: bool = true;
    type Input = TokenListInput;
    type Output = TokenListOutput;

    async fn call(
        &self,
        context: CallContext,
        input: TokenListInput,
    ) -> Result<TokenListOutput, OperationError> {
        require_signed_in(&context)?;
        let subject = match (input.user, &context.caller) {
            (None, Caller::Local | Caller::Seed) => None,
            (user, _) => Some(Subject::of(user, &context)?),
        };
        let tokens = self
            .auth
            .store()
            .call(move |connection| {
                let user_id = subject
                    .map(|subject| subject.user_id(connection))
                    .transpose()?;
                token::list(connection, user_id.as_ref())
            })
            .await?;
        Ok(TokenListOutput { tokens })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TokenRemoveInput {
    pub token_id: TokenId,
}

pub struct TokenRemove {
    auth: Auth,
}

impl Operation for TokenRemove {
    const NAME: &'static str = "token_remove";
    const DESCRIPTION: &'static str = "Revoke a Token. Requests using it fail from now on.";
    type Input = TokenRemoveInput;
    type Output = Token;

    async fn call(
        &self,
        context: CallContext,
        input: TokenRemoveInput,
    ) -> Result<Token, OperationError> {
        require_signed_in(&context)?;
        Ok(self
            .auth
            .store()
            .call(move |connection| token::remove(connection, &input.token_id))
            .await?)
    }
}
