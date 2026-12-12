//! Who may call: users who sign in by password or OIDC, their Sessions, and Tokens for
//! agents. [`authenticate`] resolves the [`Caller`](bowerbird_core::Caller) for every HTTP
//! request; nothing over HTTP goes without one.

mod auth;
mod auth_settings;
mod caller_names;
mod oidc;
mod operations;
mod password;
mod routes;
mod session;
mod token;
mod user;
mod value;

pub use auth::{Auth, AuthError, Credential, MIGRATIONS};
pub use auth_settings::{AuthSettings, OidcSettings, SeedSettings};
pub use bowerbird_core::id::TokenId;
pub use caller_names::names as caller_names;
pub use operations::register;
pub use routes::{ANONYMOUS_PATHS, AUTH_PATH, SETUP_PATH, authenticate, router};
pub use token::Token;
pub use user::{Email, User};
pub use value::TokenValue;
