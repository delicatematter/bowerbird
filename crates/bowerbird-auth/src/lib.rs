//! Who may call: users who sign in by password or OIDC, their Sessions, and Tokens agents
//! get through MCP login. [`authenticate`] resolves the [`Caller`](bowerbird_core::Caller)
//! for every HTTP request; nothing over HTTP goes without one.

mod auth;
mod auth_settings;
mod caller_names;
mod credential;
mod mcp_login;
mod oidc;
mod operations;
mod password;
mod routes;
mod session;
mod token;
mod user;
mod value;

pub use auth::{Auth, AuthError, TABLES};
pub use auth_settings::{AuthSettings, OidcSettings};
pub use bowerbird_core::id::TokenId;
pub use caller_names::{CallerName, names as caller_names};
pub use mcp_login::{Agent, MCP_PATH};
pub use operations::register;
pub use routes::{
    ANONYMOUS_PATHS, AUTH_PATH, Consented, OidcStarted, SETUP_PATH, SessionState, SignedIn,
    authenticate, authenticate_agent, page_takes_get, router,
};
pub use session::session_key;
pub use token::Token;
pub use user::{Email, User};
pub use value::TokenValue;

/// Each user's New Want Profile, which the wants crate's want_add and profile_list read and
/// write.
pub mod new_want_profile {
    pub use crate::user::{
        UserNewWantProfile, new_want_profile as of, new_want_profiles as every,
        set_new_want_profile as set,
    };
}
