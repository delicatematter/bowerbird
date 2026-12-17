use bowerbird_core::{Span, ValidationError, url_field};
use bowerbird_secrets::SecretName;
use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(extend("x-order" = ["public_url", "oidc", "token_lifetime"]))]
pub struct AuthSettings {
    /// How long an agent stays signed in after MCP login.
    pub token_lifetime: Span,
    /// The address people open Bowerbird at.
    ///
    /// Like `https://bowerbird.example.com`. Without it, agents cannot use MCP login and `oidc`
    /// cannot be set.
    #[schemars(example = "https://bowerbird.example")]
    pub public_url: Option<String>,
    /// Sign in with Google, Authentik or another OpenID provider.
    ///
    /// Anyone it signs in from `allowed_domains` gets an account here the first time. If empty,
    /// people sign in only with their email and password.
    pub oidc: Option<OidcSettings>,
}

impl Default for AuthSettings {
    fn default() -> Self {
        Self {
            token_lifetime: Span::days(90),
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
        let lifetime = self.token_lifetime.is_zero().then(|| {
            ValidationError::new("auth.token_lifetime", "a length of time over 0s, like 6h")
        });
        lifetime.into_iter().chain(public).chain(issuer).collect()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-order" = ["issuer", "client_id", "client_secret", "provider_name", "allowed_domains"]))]
pub struct OidcSettings {
    /// The provider's issuer URL, like `https://accounts.google.com`.
    ///
    /// It must start with `https://` unless the provider runs on this machine.
    #[schemars(example = "https://accounts.google.com")]
    pub issuer: String,
    /// The client ID the provider gave you.
    #[schemars(example = "bowerbird".to_owned())]
    pub client_id: String,
    /// The client secret the provider gave you.
    pub client_secret: SecretName,
    /// The name on the sign-in button.
    #[serde(default = "default_provider_name")]
    #[schemars(example = "Google".to_owned())]
    pub provider_name: String,
    /// Only emails at these domains may sign in.
    ///
    /// Like `example.com`. If empty, anyone the provider signs in may, so set it when the provider
    /// is open to everyone, as Google is.
    #[serde(default)]
    #[schemars(example = ["example.com"])]
    pub allowed_domains: Vec<String>,
}

fn default_provider_name() -> String {
    "single sign-on".to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_lifetime_of_0s_is_refused_by_its_key() {
        let settings = AuthSettings {
            token_lifetime: Span::ZERO,
            ..AuthSettings::default()
        };
        let fields: Vec<String> = settings.validate().into_iter().map(|e| e.field).collect();
        assert_eq!(fields, ["auth.token_lifetime"]);
    }
}
