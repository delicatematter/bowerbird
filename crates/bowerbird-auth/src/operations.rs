use bowerbird_core::id::{ApiTokenId, UserId};
use bowerbird_core::{
    CallContext, Caller, ErrorKind, NoInput, Operation, OperationError, Registry, RegistryError,
};
use bowerbird_store::StoreError;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::api_token::{self, ApiToken};
use crate::auth::{Auth, AuthError};
use crate::password;
use crate::token::Token;
use crate::user::{self, NewUser, User};

pub fn register(registry: &mut Registry, auth: &Auth) -> Result<(), RegistryError> {
    registry
        .register(UserAdd { auth: auth.clone() })?
        .register(UserList { auth: auth.clone() })?
        .register(UserRemove { auth: auth.clone() })?
        .register(ApiTokenAdd { auth: auth.clone() })?
        .register(ApiTokenList { auth: auth.clone() })?
        .register(ApiTokenRemove { auth: auth.clone() })?;
    Ok(())
}

/// Managing credentials needs someone accountable: never an `Anonymous` HTTP caller or a
/// Webhook, so the first user comes from the CLI in-process.
fn require_signed_in(context: &CallContext) -> Result<(), OperationError> {
    match context.caller {
        Caller::Local | Caller::User(_) => Ok(()),
        Caller::Anonymous | Caller::Webhook { .. } => Err(OperationError::new(
            ErrorKind::Unauthenticated,
            "managing users and API tokens needs a signed-in caller",
        )
        .with_hint("run it with the bowerbird CLI on the server, without --server")),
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

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UserAddInput {
    pub name: String,
    /// At least 8 characters. A user needs a password, an OIDC subject, or both.
    #[serde(default)]
    #[schemars(extend("writeOnly" = true))]
    pub password: Option<String>,
    /// The `sub` claim your OIDC provider issues for this person; the sign-in page shows
    /// it to anyone not linked yet.
    #[serde(default)]
    pub oidc_subject: Option<String>,
}

pub struct UserAdd {
    auth: Auth,
}

impl Operation for UserAdd {
    const NAME: &'static str = "user_add";
    const DESCRIPTION: &'static str = "Add a user who can sign in to the UI and own API tokens. \
        Once one exists, every HTTP caller must sign in, unless auth.allow_anonymous is set.";
    type Input = UserAddInput;
    type Output = User;

    async fn call(
        &self,
        context: CallContext,
        input: UserAddInput,
    ) -> Result<User, OperationError> {
        require_signed_in(&context)?;
        let name = input.name.trim().to_owned();
        if name.is_empty() {
            return Err(OperationError::new(
                ErrorKind::InvalidInput,
                "name is empty",
            ));
        }
        if input.password.is_none() && input.oidc_subject.is_none() {
            return Err(OperationError::new(
                ErrorKind::InvalidInput,
                "the user could never sign in",
            )
            .with_hint("give a password, an oidc_subject, or both"));
        }
        let password_hash = match input.password {
            Some(password) if password.chars().count() < password::MIN_LENGTH => {
                return Err(OperationError::new(
                    ErrorKind::InvalidInput,
                    format!(
                        "password is shorter than {} characters",
                        password::MIN_LENGTH
                    ),
                ));
            }
            Some(password) => Some(self.auth.hash_password(password).await?),
            None => None,
        };
        let message = format!("a user named {name} or with that OIDC subject exists");
        let new = NewUser {
            name,
            password_hash,
            oidc_subject: input.oidc_subject,
        };
        let user = self
            .auth
            .store()
            .call(move |connection| user::add(connection, new))
            .await
            .map_err(|error| conflict(error, message))?;
        self.auth.mark_configured();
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
pub struct UserRemoveInput {
    pub name: String,
}

pub struct UserRemove {
    auth: Auth,
}

impl Operation for UserRemove {
    const NAME: &'static str = "user_remove";
    const DESCRIPTION: &'static str =
        "Remove a user with their sessions and API tokens. Sign-in stays required.";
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
            .call(move |connection| user::remove(connection, &input.name))
            .await?)
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ApiTokenAddInput {
    /// What the token is for, e.g. the agent's name. Unique per user.
    pub name: String,
    /// The user the token signs in as. Defaults to the caller; required from the CLI.
    #[serde(default)]
    pub user: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ApiTokenAddOutput {
    pub api_token: ApiToken,
    /// Send as `Authorization: Bearer <token>`. Shown only this once; it cannot be
    /// recovered, only removed and replaced.
    pub token: String,
}

pub struct ApiTokenAdd {
    auth: Auth,
}

impl Operation for ApiTokenAdd {
    const NAME: &'static str = "api_token_add";
    const DESCRIPTION: &'static str =
        "Create an API token for REST and MCP. The token is in the output once and never again.";
    type Input = ApiTokenAddInput;
    type Output = ApiTokenAddOutput;

    async fn call(
        &self,
        context: CallContext,
        input: ApiTokenAddInput,
    ) -> Result<ApiTokenAddOutput, OperationError> {
        require_signed_in(&context)?;
        let name = input.name.trim().to_owned();
        if name.is_empty() {
            return Err(OperationError::new(
                ErrorKind::InvalidInput,
                "name is empty",
            ));
        }
        let owner = match (input.user, &context.caller) {
            (Some(name), _) => Some(Owner::Named(name)),
            (None, Caller::User(user_id)) => Some(Owner::Id(user_id.clone())),
            (None, Caller::Local | Caller::Anonymous | Caller::Webhook { .. }) => None,
        };
        let Some(owner) = owner else {
            return Err(OperationError::new(
                ErrorKind::InvalidInput,
                "which user should the token sign in as?",
            )
            .with_hint("pass user"));
        };
        let token = Token::api_token().map_err(AuthError::from)?;
        let hash = token.hash();
        let message = format!("that user already has a token named {name}");
        let api_token = self
            .auth
            .store()
            .call(move |connection| {
                let user_id = match owner {
                    Owner::Named(name) => user::get(connection, &name)?.id,
                    Owner::Id(user_id) => user_id,
                };
                api_token::add(connection, &user_id, &name, &hash)
            })
            .await
            .map_err(|error| conflict(error, message))?;
        Ok(ApiTokenAddOutput {
            api_token,
            token: token.into_exposed(),
        })
    }
}

enum Owner {
    Named(String),
    Id(UserId),
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ApiTokenListInput {
    /// Only this user's tokens.
    #[serde(default)]
    pub user: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ApiTokenListOutput {
    pub api_tokens: Vec<ApiToken>,
}

pub struct ApiTokenList {
    auth: Auth,
}

impl Operation for ApiTokenList {
    const NAME: &'static str = "api_token_list";
    const DESCRIPTION: &'static str = "List API tokens, without their secrets.";
    const READ_ONLY: bool = true;
    type Input = ApiTokenListInput;
    type Output = ApiTokenListOutput;

    async fn call(
        &self,
        context: CallContext,
        input: ApiTokenListInput,
    ) -> Result<ApiTokenListOutput, OperationError> {
        require_signed_in(&context)?;
        let api_tokens = self
            .auth
            .store()
            .call(move |connection| {
                let user_id = match input.user {
                    Some(name) => Some(user::get(connection, &name)?.id),
                    None => None,
                };
                api_token::list(connection, user_id.as_ref())
            })
            .await?;
        Ok(ApiTokenListOutput { api_tokens })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ApiTokenRemoveInput {
    pub api_token_id: ApiTokenId,
}

pub struct ApiTokenRemove {
    auth: Auth,
}

impl Operation for ApiTokenRemove {
    const NAME: &'static str = "api_token_remove";
    const DESCRIPTION: &'static str = "Revoke an API token. Requests using it fail from now on.";
    type Input = ApiTokenRemoveInput;
    type Output = ApiToken;

    async fn call(
        &self,
        context: CallContext,
        input: ApiTokenRemoveInput,
    ) -> Result<ApiToken, OperationError> {
        require_signed_in(&context)?;
        Ok(self
            .auth
            .store()
            .call(move |connection| api_token::remove(connection, &input.api_token_id))
            .await?)
    }
}
