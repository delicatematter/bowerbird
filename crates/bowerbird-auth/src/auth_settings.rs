use bowerbird_core::{ValidationError, url_field};
use bowerbird_secrets::SecretName;
use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct AuthSettings {
    /// How many days an agent stays signed in after MCP login before it must sign in again.
    pub token_days: u32,
    /// The address people open Bowerbird at, e.g. `https://bowerbird.example.com`. Without it,
    /// agents cannot use MCP login and `oidc` cannot be set.
    pub public_url: Option<String>,
    /// Lets people sign in with an account from an OpenID Connect provider, such as Google or
    /// Authentik; anyone it signs in from `allowed_domains` gets an account here the first time.
    /// If empty, people sign in only with their email and password.
    pub oidc: Option<OidcSettings>,
}

impl Default for AuthSettings {
    fn default() -> Self {
        Self {
            token_days: 90,
            public_url: None,
            oidc: None,
        }
    }
}

impl SettingsSection for AuthSettings {
    const KEY: &'static str = "auth";
    const LOCKED: &'static [(&'static str, &'static str)] = &[
        ("oidc", "could lock everyone out"),
        ("public_url", "could lock everyone out"),
    ];

    fn validate(&self) -> Vec<ValidationError> {
        let public = (self.public_url.as_deref())
            .and_then(|url| url_field::check("auth.public_url", url, None));
        let issuer = self.oidc.as_ref().and_then(|oidc| {
            url_field::check(
                "auth.oidc.issuer",
                &oidc.issuer,
                Some("auth.oidc.client_secret"),
            )
        });
        public.into_iter().chain(issuer).collect()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OidcSettings {
    /// The provider's address, which its own setup calls the issuer URL, e.g.
    /// `https://accounts.google.com`. It must start with `https://` unless the provider runs on
    /// this machine.
    pub issuer: String,
    /// The client ID the provider gave you when you registered Bowerbird with it.
    pub client_id: String,
    /// The client secret the provider gave you when you registered Bowerbird with it.
    pub client_secret: SecretName,
    /// The name on the sign-in button.
    #[serde(default = "default_provider_name")]
    pub provider_name: String,
    /// Only people whose email is at one of these domains, e.g. `example.com`, may sign in through
    /// the provider. When empty, anyone the provider signs in may, so set it when the provider is
    /// open to everyone, as Google is.
    #[serde(default)]
    pub allowed_domains: Vec<String>,
}

fn default_provider_name() -> String {
    "single sign-on".to_owned()
}
