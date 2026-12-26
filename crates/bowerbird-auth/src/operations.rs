use bowerbird_core::id::{TokenId, UserId};
use bowerbird_core::store::{StoreError, event_log};
use bowerbird_core::{
    CallContext, Caller, ErrorKind, Event, NoInput, Operation, OperationError, Registry,
    RegistryError, Span, ToolClass,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::auth::Auth;
use crate::token::{self, Token};
use crate::user::{self, DISPLAY_NAME_MAX, Email, NewUser, PASSWORD_MIN, User};

pub fn register(registry: &mut Registry, auth: &Auth) -> Result<(), RegistryError> {
    registry
        .register(UserAdd { auth: auth.clone() })?
        .register(UserList { auth: auth.clone() })?
        .register(UserSet { auth: auth.clone() })?
        .register(UserRemove { auth: auth.clone() })?
        .register(TokenList { auth: auth.clone() })?
        .register(TokenAdd { auth: auth.clone() })?
        .register(TokenRemove { auth: auth.clone() })?;
    Ok(())
}

/// The user an operation is about: the one named, else the caller.
enum Subject {
    Email(Email),
    Id(UserId),
}

impl Subject {
    fn of(email: Option<Email>, context: &CallContext) -> Self {
        match email {
            Some(email) => Self::Email(email),
            None => Self::Id(context.caller.user_id().clone()),
        }
    }

    fn user_id(self, connection: &rusqlite::Connection) -> Result<UserId, StoreError> {
        match self {
            Self::Email(email) => Ok(user::get(connection, &email)?.id),
            Self::Id(user_id) => Ok(user_id),
        }
    }
}

/// Managing users and passwords is a person's call: an agent could otherwise add a user, sign
/// in as it and remove the owner.
fn by_a_person(context: &CallContext, what: &str) -> Result<(), OperationError> {
    match context.caller {
        Caller::User(_) | Caller::OidcUser(_) => Ok(()),
        Caller::Token { .. } => Err(OperationError::new(
            ErrorKind::Forbidden,
            format!("an agent's Token cannot {what}"),
        )
        .with_hint("sign in to the web UI")),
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

/// A display name as given, trimmed: refused empty or longer than [`DISPLAY_NAME_MAX`].
pub(crate) fn display_name(text: &str) -> Result<String, OperationError> {
    short_name("display_name", text)
}

fn short_name(field: &str, text: &str) -> Result<String, OperationError> {
    let name = non_empty(field, text)?;
    if name.chars().count() > DISPLAY_NAME_MAX {
        return Err(OperationError::new(
            ErrorKind::InvalidInput,
            format!("{field} is longer than {DISPLAY_NAME_MAX} characters"),
        ));
    }
    Ok(name)
}

/// Refused shorter than `PASSWORD_MIN` characters.
pub(crate) fn new_password(password: &str) -> Result<(), OperationError> {
    if password.chars().count() < PASSWORD_MIN {
        return Err(OperationError::new(
            ErrorKind::InvalidInput,
            format!("password is shorter than {PASSWORD_MIN} characters"),
        ));
    }
    Ok(())
}

async fn hash(auth: &Auth, password: String) -> Result<String, OperationError> {
    auth.passwords_on()?;
    new_password(&password)?;
    Ok(auth.hash_password(password).await?)
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UserAddInput {
    pub email: Email,
    /// Asked for at their first sign-in when left out.
    #[serde(default)]
    #[schemars(length(max = DISPLAY_NAME_MAX))]
    pub display_name: Option<String>,
    /// Without one the user signs in through OIDC only.
    #[serde(default)]
    #[schemars(length(min = PASSWORD_MIN), extend("writeOnly" = true))]
    pub password: Option<String>,
}

pub struct UserAdd {
    auth: Auth,
}

impl Operation for UserAdd {
    const NAME: &'static str = "user_add";
    const DESCRIPTION: &'static str = "Add a user who signs in with their email, and a password \
        or OIDC. Users made by OIDC sign-in need no adding. A person's Session only: an agent's \
        Token is refused.";
    const CLASS: ToolClass = ToolClass::Person;
    type Input = UserAddInput;
    type Output = User;

    async fn call(
        &self,
        context: CallContext,
        input: UserAddInput,
    ) -> Result<User, OperationError> {
        by_a_person(&context, "add a user")?;
        let display_name = input
            .display_name
            .map(|name| display_name(&name))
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
        let by = context.caller.to_string();
        let (user, logged) = self
            .auth
            .store()
            .call(move |connection| {
                let transaction = connection.transaction()?;
                let user = user::add(&transaction, new)?;
                let logged = event_log::append(
                    &transaction,
                    &Event::UserAdded {
                        by,
                        user_id: user.id.clone(),
                        user: user.email.to_string(),
                        user_name: Some(user.name()),
                    },
                )?;
                transaction.commit()?;
                Ok((user, logged))
            })
            .await
            .map_err(|error| conflict(error, message))?;
        self.auth.bus().publish(logged);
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

    async fn call(&self, _: CallContext, _: NoInput) -> Result<UserListOutput, OperationError> {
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
    /// Default: the caller.
    #[serde(default)]
    pub email: Option<Email>,
    /// The name the web UI shows.
    #[serde(default)]
    #[schemars(length(max = DISPLAY_NAME_MAX))]
    pub display_name: Option<String>,
    /// The caller's own. Ends their Sessions and revokes their Tokens.
    #[serde(default)]
    #[schemars(length(min = PASSWORD_MIN), extend("writeOnly" = true))]
    pub password: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct UserSetOutput {
    #[serde(flatten)]
    pub user: User,
    /// What changed, e.g. `display name Ann → Anna · password`; null when the user already
    /// was as asked: nothing is logged.
    pub change: Option<String>,
}

pub struct UserSet {
    auth: Auth,
}

impl Operation for UserSet {
    const NAME: &'static str = "user_set";
    const DESCRIPTION: &'static str = "Change a user's display name, or your own password. Only \
        a person's Session may set a password, never an agent's Token. Its current display name \
        changes nothing: `change` null.";
    const CLASS: ToolClass = ToolClass::Settings;
    type Input = UserSetInput;
    type Output = UserSetOutput;

    async fn call(
        &self,
        context: CallContext,
        input: UserSetInput,
    ) -> Result<UserSetOutput, OperationError> {
        if input.password.is_some() {
            by_a_person(&context, "change a password")?;
            self.auth.passwords_on()?;
        }
        let subject = Subject::of(input.email, &context);
        let display_name = input
            .display_name
            .map(|name| display_name(&name))
            .transpose()?;
        let user_id = self
            .auth
            .store()
            .call(move |connection| subject.user_id(connection))
            .await?;
        let password_hash = match input.password {
            // No reset of any kind: a lost password means wiping the store.
            Some(_) if *context.caller.user_id() != user_id => {
                return Err(OperationError::new(
                    ErrorKind::Forbidden,
                    "only its own user changes a password",
                ));
            }
            Some(password) => Some(hash(&self.auth, password).await?),
            None => None,
        };
        let caller = context.caller.clone();
        let by = caller.to_string();
        let now = self.auth.now();
        let (user, change, logged) = self
            .auth
            .store()
            .call(move |connection| {
                let transaction = connection.transaction()?;
                let before = user::by_id(&transaction, &user_id)?;
                let display_name =
                    display_name.filter(|name| before.display_name.as_ref() != Some(name));
                let mut change = Vec::new();
                if let Some(name) = &display_name {
                    change.push(match &before.display_name {
                        Some(was) => format!("display name {was} → {name}"),
                        None => format!("display name {name}"),
                    });
                }
                if password_hash.is_some() {
                    change.push("password".to_owned());
                }
                let change = (!change.is_empty()).then(|| change.join(" · "));
                if let Some(display_name) = &display_name {
                    user::set_display_name(&transaction, &user_id, display_name)?;
                }
                let password = password_hash.is_some();
                if let Some(hash) = password_hash {
                    user::set_password(&transaction, &user_id, &hash)?;
                }
                let user = user::by_id(&transaction, &user_id)?;
                let mut logged = Vec::new();
                if display_name.is_some() || password {
                    logged.push(event_log::append(
                        &transaction,
                        &Event::UserChanged {
                            by,
                            user_id: user_id.clone(),
                            user: user.email.to_string(),
                            user_name: Some(before.name()),
                            display_name,
                            password,
                        },
                    )?);
                }
                if password {
                    // After a leak, the new password should be the only way back in.
                    logged.extend(token::revoke_all(&transaction, &user_id, &caller, now)?);
                }
                transaction.commit()?;
                Ok((user, change, logged))
            })
            .await?;
        for logged in logged {
            self.auth.bus().publish(logged);
        }
        Ok(UserSetOutput { user, change })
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
    const DESCRIPTION: &'static str = "Remove a user with their Sessions and Tokens; never the \
        last. A person's Session only: an agent's Token is refused.";
    const CLASS: ToolClass = ToolClass::Person;
    const DESTRUCTIVE: bool = true;
    type Input = UserRemoveInput;
    type Output = User;

    async fn call(
        &self,
        context: CallContext,
        input: UserRemoveInput,
    ) -> Result<User, OperationError> {
        by_a_person(&context, "remove a user")?;
        let (user, logged) = self
            .auth
            .store()
            .call(move |connection| user::remove(connection, &input.email, &context.caller))
            .await?;
        self.auth.bus().publish(logged);
        Ok(user)
    }
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TokenListOutput {
    pub tokens: Vec<Token>,
    /// The MCP address an agent connects to; none without `server.public_url`.
    pub mcp_url: Option<String>,
}

pub struct TokenList {
    auth: Auth,
}

impl Operation for TokenList {
    const NAME: &'static str = "token_list";
    const DESCRIPTION: &'static str = "Every valid Token: its agent, the user it signs in as, \
        and when it ends; and `mcp_url`, the MCP address. An agent's Token comes only from MCP \
        login, which a signed-in person allows in a browser. A `metrics_only` one is a \
        scraper's: it only reads /metrics. REST also takes a Session from POST \
        /auth/sign-in.";
    const READ_ONLY: bool = true;
    type Input = NoInput;
    type Output = TokenListOutput;

    async fn call(&self, _: CallContext, _: NoInput) -> Result<TokenListOutput, OperationError> {
        let now = self.auth.now();
        let tokens = self
            .auth
            .store()
            .call(move |connection| token::list(connection, now))
            .await?;
        let mcp_url = self
            .auth
            .mcp_login()
            .map(|login| login.resource().to_owned());
        Ok(TokenListOutput { tokens, mcp_url })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TokenAddInput {
    /// What the list and Activity call it, like the scraper's name.
    pub name: String,
    /// How long it lasts, like `90d`. Never ends when left out.
    pub lifetime: Option<Span>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TokenAddOutput {
    pub token: Token,
    /// The Token to send as `Authorization: Bearer`. Answered this once; Bowerbird keeps no
    /// copy.
    pub value: String,
}

pub struct TokenAdd {
    auth: Auth,
}

impl Operation for TokenAdd {
    const NAME: &'static str = "token_add";
    const DESCRIPTION: &'static str = "Make a Token that only reads /metrics, for a Prometheus \
        scraper. It lasts for `lifetime`, else until token_remove. `value` is answered this once. A person's \
        Session only: an agent's Token is refused.";
    const CLASS: ToolClass = ToolClass::Person;
    type Input = TokenAddInput;
    type Output = TokenAddOutput;

    async fn call(
        &self,
        context: CallContext,
        input: TokenAddInput,
    ) -> Result<TokenAddOutput, OperationError> {
        by_a_person(&context, "make a Token")?;
        let name = short_name("name", &input.name)?;
        if input.lifetime.is_some_and(Span::is_zero) {
            return Err(OperationError::new(
                ErrorKind::InvalidInput,
                "lifetime takes a length of time over 0s, like 90d",
            ));
        }
        let user = context.caller.user_id().clone();
        let (token, value) = self
            .auth
            .start_metrics_token(user, name, input.lifetime)
            .await?;
        Ok(TokenAddOutput {
            token,
            value: value.into_exposed(),
        })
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
    const DESCRIPTION: &'static str = "Revoke a Token. Requests using it fail from now on. \
        A person's Session only: an agent's Token is refused.";
    const CLASS: ToolClass = ToolClass::Person;
    const DESTRUCTIVE: bool = true;
    type Input = TokenRemoveInput;
    type Output = Token;

    async fn call(
        &self,
        context: CallContext,
        input: TokenRemoveInput,
    ) -> Result<Token, OperationError> {
        by_a_person(&context, "revoke a Token")?;
        let now = self.auth.now();
        let (token, logged) = self
            .auth
            .store()
            .call(move |connection| {
                token::revoke(connection, &input.token_id, &context.caller, now)
            })
            .await?;
        self.auth.bus().publish(logged);
        Ok(token)
    }
}
