use bowerbird_secrets::SecretName;
use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct AuthSettings {
    /// How long a sign-in to Bowerbird lasts before the person signs in again. At least 1.
    pub session_days: u32,
    /// How long an agent's Token from MCP login lasts before it logs in again. At least 1.
    pub token_days: u32,
    /// The address people reach Bowerbird at, e.g. `https://bowerbird.example.com`. Sign-in through
    /// an OIDC provider needs it to send people back here, and MCP login to name this server.
    pub public_url: Option<String>,
    /// Whether people can sign in with an email and password. Off, only the OIDC provider signs
    /// people in, so `oidc` must be set.
    pub password: bool,
    /// Sign-in through an OpenID Connect provider. Anyone it vouches for, within `allowed_domains`,
    /// becomes a user at their first sign-in. Unset: no provider.
    pub oidc: Option<OidcSettings>,
}

impl Default for AuthSettings {
    fn default() -> Self {
        Self {
            session_days: 30,
            token_days: 90,
            public_url: None,
            password: true,
            oidc: None,
        }
    }
}

impl SettingsSection for AuthSettings {
    const KEY: &'static str = "auth";
    const LOCKED: &'static [(&'static str, &'static str)] = &[
        ("password", "could lock everyone out"),
        ("oidc", "could lock everyone out"),
        ("public_url", "could lock everyone out"),
    ];
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OidcSettings {
    /// The provider's issuer URL; Bowerbird reads `<issuer>/.well-known/openid-configuration`. Must
    /// be https unless it is on this machine.
    pub issuer: String,
    /// The client id the provider gave Bowerbird.
    pub client_id: String,
    /// The Secret holding the client secret the provider gave Bowerbird.
    pub client_secret: SecretName,
    /// The name on the sign-in button.
    #[serde(default = "default_provider_name")]
    pub provider_name: String,
    /// Only verified emails at these domains may sign in, e.g. `example.com`. Empty: any verified
    /// email the provider vouches for, so set it for a public provider.
    #[serde(default)]
    pub allowed_domains: Vec<String>,
}

fn default_provider_name() -> String {
    "single sign-on".to_owned()
}
