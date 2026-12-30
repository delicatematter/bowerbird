//! Who may call: users who sign in by password, OIDC or a proxy, their Sessions, and Tokens, which
//! agents get through MCP login or a person makes, each with its scopes. [`authenticate`] resolves the [`Caller`](bowerbird_core::Caller)
//! for every HTTP request; nothing over HTTP goes without one.

mod auth;
mod auth_settings;
mod caller_names;
mod credential;
mod jwt;
mod mcp_login;
mod oidc;
mod operations;
mod password;
mod proxy;
mod routes;
mod session;
mod sign_in_limit;
mod token;
mod user;
mod value;

pub use auth::{Auth, AuthError, OidcButton, SetupUnfinished, TABLES};
pub use auth_settings::{AuthSettings, OidcSettings, PasswordSettings, SignInProvider};
pub use bowerbird_core::id::TokenId;
pub use caller_names::{CallerName, names as caller_names};
pub use mcp_login::{Agent, MCP_PATH};
pub use operations::register;
pub use password::Password;
pub use routes::{
    ANONYMOUS_PATHS, AUTH_PATH, Consented, OidcStarted, SETUP_PATH, SessionState, SignInMethod,
    SignedIn, SignedOut, authenticate, authenticate_agent, authenticate_metrics, page_takes_get,
    router,
};
pub use session::{SESSION_USE, session_key};
pub use token::Token;
pub use user::{Email, User};
pub use value::TokenValue;

/// Each user's New Want Profile, which the wants crate's operations read and write.
pub mod new_want_profile {
    pub use crate::user::{
        is_a_new_want_profile as is_anyones, new_want_profile as of,
        rename_new_want_profile as rename, set_new_want_profile as set,
        set_new_want_profile_where_none as set_where_none,
    };
}
