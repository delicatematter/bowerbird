//! Who may call: users with passwords or OIDC, UI sessions, and API tokens for agents.
//! [`authenticate`] resolves the [`Caller`](bowerbird_core::Caller) for every HTTP request.

mod api_token;
mod auth;
mod auth_settings;
mod oidc;
mod operations;
mod password;
mod routes;
mod session;
mod token;
mod user;

pub use api_token::ApiToken;
pub use auth::{Auth, AuthError, Credential, MIGRATIONS};
pub use auth_settings::{AuthSettings, OidcSettings};
pub use bowerbird_core::id::ApiTokenId;
pub use operations::register;
pub use routes::{LOGIN_PATH, LOGOUT_PATH, authenticate, router};
pub use token::Token;
pub use user::User;
