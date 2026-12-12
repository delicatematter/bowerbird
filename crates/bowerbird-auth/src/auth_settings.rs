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
    /// Sign in with an email and password. Without OIDC this must stay on.
    pub password: bool,
    /// Sign in through an OpenID Connect provider. Until a user exists, its first sign-in
    /// can also be how setup ends.
    pub oidc: Option<OidcSettings>,
    /// A user, a Token, or both, made sure of at every start. For tests and scripts.
    pub seed: Option<SeedSettings>,
}

impl Default for AuthSettings {
    fn default() -> Self {
        Self {
            session_days: 30,
            public_url: None,
            password: true,
            oidc: None,
            seed: None,
        }
    }
}

impl SettingsSection for AuthSettings {
    const KEY: &'static str = "auth";
    const LOCKED: &'static [(&'static str, &'static str)] = &[
        ("password", "could lock everyone out"),
        ("oidc", "could lock everyone out"),
        ("public_url", "could lock everyone out"),
        ("seed", "signs in without a password"),
    ];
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
    /// Only verified emails at these domains may sign in, e.g. `example.com`. Empty: any
    /// verified email the provider vouches for, so set it for a public provider.
    #[serde(default)]
    pub allowed_domains: Vec<String>,
}

fn default_provider_name() -> String {
    "single sign-on".to_owned()
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SeedSettings {
    /// The user to make sure of. Without one, no user is seeded, setup still shows, and the
    /// Token belongs to nobody.
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub display_name: Option<String>,
    /// Set as the user's password at every start.
    #[serde(default)]
    pub password: Option<Secret>,
    /// A Token named `seed` with this value, which must start with `bbt_`.
    #[serde(default)]
    pub token: Option<Secret>,
}
