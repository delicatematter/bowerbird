use bowerbird_core::{Span, ValidationError, url_field};
use bowerbird_secrets::SecretName;
use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(extend("x-order" = ["public_url", "lets_encrypt", "password", "oidc", "token_lifetime"]))]
pub struct AuthSettings {
    /// How long an agent stays signed in after MCP login.
    pub token_lifetime: Span,
    /// The address people open Bowerbird at.
    ///
    /// Like `https://bowerbird.example.com`. Without it, agents cannot use MCP login and `oidc`
    /// cannot be turned on. Its `/sign-in` is the address to allow at the OIDC provider.
    #[schemars(example = "https://bowerbird.example")]
    pub public_url: Option<String>,
    /// The email of the Let's Encrypt account.
    ///
    /// Set, Bowerbird gets a certificate for the DNS name in `public_url`, serves HTTPS with it on
    /// `serve.listen` and renews it. Let's Encrypt checks the name on port 443, which must reach
    /// `serve.listen`.
    #[schemars(example = "you@example.com")]
    pub lets_encrypt: Option<String>,
    /// Sign in with an email and password.
    pub password: PasswordSettings,
    /// Sign in with Google, Authentik or another OpenID provider.
    ///
    /// Anyone it signs in from `allowed_domains` gets an account here the first time.
    pub oidc: Option<OidcSettings>,
}

impl Default for AuthSettings {
    fn default() -> Self {
        Self {
            token_lifetime: Span::days(90),
            public_url: None,
            lets_encrypt: None,
            password: PasswordSettings::default(),
            oidc: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct PasswordSettings {
    /// Sign in with an email and password.
    ///
    /// It turns off only while `auth.oidc` is on, and only from a Session made through OIDC.
    /// Stored passwords are kept: turned on again, they sign in again.
    pub enabled: bool,
}

impl Default for PasswordSettings {
    fn default() -> Self {
        Self { enabled: true }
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
        let needs_url = (self.oidc_on() && self.public_url.is_none()).then(|| {
            ValidationError::new(
                "auth.oidc.enabled",
                "needs auth.public_url, to build its Redirect URL",
            )
        });
        // Else no one could sign in. The settings file and the environment are refused too.
        let needs_oidc = (!self.password.enabled && !self.oidc_on()).then(|| {
            ValidationError::new(
                "auth.password.enabled",
                "can be off only while auth.oidc is on",
            )
        });
        lifetime
            .into_iter()
            .chain(public)
            .chain(issuer)
            .chain(needs_url)
            .chain(self.public_url_needed())
            .chain(needs_oidc)
            .chain(self.lets_encrypt_refused())
            .collect()
    }
}

impl AuthSettings {
    /// `auth.oidc` set and enabled.
    pub fn oidc_on(&self) -> bool {
        self.oidc.as_ref().is_some_and(|oidc| oidc.enabled)
    }

    /// The DNS name Let's Encrypt certifies: `public_url`'s host, while `lets_encrypt` is set.
    pub fn lets_encrypt_name(&self) -> Option<String> {
        self.lets_encrypt.as_ref()?;
        dns_name(self.public_url.as_deref()?)
    }

    /// Why `public_url` cannot be unset: what is on and needs it.
    fn public_url_needed(&self) -> Option<ValidationError> {
        if self.public_url.is_some() {
            return None;
        }
        let needed_by = match (self.oidc_on(), self.lets_encrypt.is_some()) {
            (true, true) => "auth.oidc and auth.lets_encrypt are",
            (true, false) => "auth.oidc is",
            (false, true) => "auth.lets_encrypt is",
            (false, false) => return None,
        };
        Some(ValidationError::new(
            "auth.public_url",
            format!("cannot be empty while {needed_by} on"),
        ))
    }

    fn lets_encrypt_refused(&self) -> Option<ValidationError> {
        let email = self.lets_encrypt.as_deref()?;
        let refused = |message: &str| Some(ValidationError::new("auth.lets_encrypt", message));
        // Without one, `public_url_needed` refuses.
        let url = self.public_url.as_deref()?;
        if dns_name(url).is_none() {
            return refused("needs auth.public_url at https:// and a DNS name, not an IP address");
        }
        match email.split_once('@') {
            Some((name, domain)) if !name.is_empty() && domain.contains('.') => None,
            _ => refused("an email, like you@example.com"),
        }
    }
}

/// A public DNS name Let's Encrypt can check: an https URL's host with a dot, not an IP.
fn dns_name(url: &str) -> Option<String> {
    let url = url::Url::parse(url).ok()?;
    match url.host()? {
        url::Host::Domain(name) if url.scheme() == "https" && name.contains('.') => {
            Some(name.to_owned())
        }
        _ => None,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-order" = ["enabled", "issuer", "client_id", "client_secret", "provider_name", "allowed_domains"]))]
pub struct OidcSettings {
    /// Sign in with the provider below.
    ///
    /// It turns on only with `auth.public_url` set, and off only from a Session made with a
    /// password. Off keeps the provider's settings. A block stored without it reads as on, so
    /// an older build's OIDC keeps signing in.
    #[serde(default = "on")]
    pub enabled: bool,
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

fn on() -> bool {
    true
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
            enabled: true,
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
        let fields: Vec<&str> = errors.iter().map(|e| e.field.as_str()).collect();
        assert_eq!(fields, ["auth.oidc.enabled", "auth.public_url"]);
        assert!(errors[0].message.contains("auth.public_url"), "{errors:?}");
        settings.public_url = Some("https://bowerbird.example.com".into());
        assert!(settings.validate().is_empty());
    }

    #[test]
    fn lets_encrypt_needs_an_https_dns_name_and_an_email() {
        let refusal = |public_url: Option<&str>, email: &str| {
            let settings = AuthSettings {
                public_url: public_url.map(str::to_owned),
                lets_encrypt: Some(email.to_owned()),
                ..AuthSettings::default()
            };
            let errors = settings.validate();
            let key = match public_url {
                Some(_) => "auth.lets_encrypt",
                None => "auth.public_url",
            };
            assert!(errors.iter().all(|e| e.field == key), "{errors:?}");
            errors.first().map(|e| e.message.clone())
        };
        let named = "https://bowerbird.example.com";
        assert_eq!(refusal(Some(named), "you@example.com"), None);
        let without = refusal(None, "you@example.com").unwrap_or_default();
        assert!(without.contains("auth.lets_encrypt"), "{without}");
        for url in [
            "http://bowerbird.example.com",
            "https://192.0.2.1",
            "https://localhost",
        ] {
            assert!(refusal(Some(url), "you@example.com").is_some(), "{url}");
        }
        for email in ["", "you", "you@example", "@example.com"] {
            assert!(refusal(Some(named), email).is_some(), "{email:?}");
        }
        let settings = AuthSettings {
            public_url: Some(named.to_owned()),
            lets_encrypt: Some("you@example.com".to_owned()),
            ..AuthSettings::default()
        };
        let name = settings.lets_encrypt_name();
        assert_eq!(name.as_deref(), Some("bowerbird.example.com"));
    }
}
