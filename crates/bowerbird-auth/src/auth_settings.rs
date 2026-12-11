use bowerbird_settings::{Secret, SettingsSection};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct AuthSettings {
    /// How long a sign-in to the UI lasts, in days.
    pub session_days: u32,
    /// The URL people reach Bowerbird at, e.g. https://bowerbird.example.com. OIDC needs it
    /// for its redirect; an https URL also marks cookies Secure.
    pub public_url: Option<String>,
    /// Sign in through an OpenID Connect provider as well as with a password.
    pub oidc: Option<OidcSettings>,
    /// Callers without credentials are anonymous and may call every operation except
    /// managing users and API tokens, even after a user exists; `serve` may bind any
    /// address. Only where everyone who can reach it is trusted, or behind something else
    /// that authenticates, such as an SSO proxy.
    pub allow_anonymous: bool,
}

impl Default for AuthSettings {
    fn default() -> Self {
        Self {
            session_days: 30,
            public_url: None,
            oidc: None,
            allow_anonymous: false,
        }
    }
}

impl SettingsSection for AuthSettings {
    const KEY: &'static str = "auth";
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OidcSettings {
    /// Issuer URL; `<issuer>/.well-known/openid-configuration` must exist.
    pub issuer: String,
    pub client_id: String,
    pub client_secret: Secret,
    /// Label of the sign-in button.
    #[serde(default = "default_provider_name")]
    pub provider_name: String,
}

fn default_provider_name() -> String {
    "single sign-on".to_owned()
}
