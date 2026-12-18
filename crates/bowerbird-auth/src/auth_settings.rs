use bowerbird_core::{Span, ValidationError, url_field};
use bowerbird_secrets::SecretName;
use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(extend("x-order" = ["public_url", "oidc", "password_sign_in", "token_lifetime"]))]
pub struct AuthSettings {
    /// How long an agent stays signed in after MCP login.
    pub token_lifetime: Span,
    /// The address people open Bowerbird at.
    ///
    /// Like `https://bowerbird.example.com`. Without it, agents cannot use MCP login and `oidc`
    /// cannot be turned on. Its `/sign-in` is the address to allow at the OIDC provider.
    #[schemars(example = "https://bowerbird.example")]
    pub public_url: Option<String>,
    /// Sign in with Google, Authentik or another OpenID provider.
    ///
    /// Anyone it signs in from `allowed_domains` gets an account here the first time. If empty,
    /// people sign in only with their email and password.
    pub oidc: Option<OidcSettings>,
    /// Sign in with an email and password.
    ///
    /// It can be off only while `oidc` is set, and only a Session made through `oidc` turns it
    /// off here. Stored passwords are kept: turned on again, they sign in again.
    pub password_sign_in: bool,
}

impl Default for AuthSettings {
    fn default() -> Self {
        Self {
            token_lifetime: Span::days(90),
            public_url: None,
            oidc: None,
            password_sign_in: true,
        }
    }
}

impl SettingsSection for AuthSettings {
    const KEY: &'static str = "auth";
    const RESTART: &'static [(&'static str, &'static str)] = &[
        ("oidc", "Built once at start"),
        ("public_url", "Built once at start"),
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
        let needs_url = (self.oidc.is_some() && self.public_url.is_none()).then(|| {
            ValidationError::new(
                "auth.oidc",
                "needs auth.public_url, to build its Redirect URL",
            )
        });
        // Else no one could sign in. The settings file and the environment are refused too.
        let needs_oidc = (!self.password_sign_in && self.oidc.is_none()).then(|| {
            ValidationError::new(
                "auth.password_sign_in",
                "can be off only while auth.oidc is set",
            )
        });
        lifetime
            .into_iter()
            .chain(public)
            .chain(issuer)
            .chain(needs_url)
            .chain(needs_oidc)
            .collect()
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

    #[test]
    fn oidc_without_a_public_url_is_refused_by_the_oidc_key_naming_the_url() {
        let oidc = OidcSettings {
            issuer: "https://id.example.com".into(),
            client_id: "bowerbird".into(),
            client_secret: SecretName::try_new("auth.oidc.client_secret").unwrap(),
            provider_name: default_provider_name(),
            allowed_domains: Vec::new(),
        };
        let mut settings = AuthSettings {
            oidc: Some(oidc),
            ..AuthSettings::default()
        };
        let errors = settings.validate();
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].field, "auth.oidc");
        assert!(errors[0].message.contains("auth.public_url"), "{errors:?}");
        settings.public_url = Some("https://bowerbird.example.com".into());
        assert!(settings.validate().is_empty());
    }
}
