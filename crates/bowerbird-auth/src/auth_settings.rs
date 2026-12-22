use bowerbird_core::{Frequency, Span, ValidationError, url_field};
use bowerbird_secrets::SecretName;
use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(extend("x-order" = ["password", "oidc", "token_lifetime"]))]
pub struct AuthSettings {
    /// How long an agent stays signed in after MCP login.
    pub token_lifetime: Span,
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
            password: PasswordSettings::default(),
            oidc: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(extend("x-order" = ["enabled", "tries", "hourly_tries"]))]
pub struct PasswordSettings {
    /// Sign in with an email and password.
    ///
    /// It turns off only while `auth.oidc` is on, and only from a Session made through OIDC.
    /// Stored passwords are kept: turned on again, they sign in again.
    pub enabled: bool,
    /// Password sign-ins a minute, for everyone together.
    ///
    /// Right and wrong ones count. Over it, each is refused until one fits again: at 10/m, one
    /// each 6 s. OIDC has no limit.
    pub tries: Frequency,
    /// Password sign-ins an hour, for everyone together.
    ///
    /// On average: as many may come at once after a quiet hour. At 100/h, one fits again each
    /// 36 s.
    pub hourly_tries: Frequency,
}

impl Default for PasswordSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            tries: Frequency::new(10, Span::minutes(1)),
            hourly_tries: Frequency::new(100, Span::hours(1)),
        }
    }
}

impl SettingsSection for AuthSettings {
    const KEY: &'static str = "auth";
    const RESTART: &'static [(&'static str, &'static str)] = &[("oidc", "Built once at start")];

    fn validate(&self) -> Vec<ValidationError> {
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
        // Else no one could sign in. The settings file and the environment are refused too.
        let needs_oidc = (!self.password.enabled && !self.oidc_on()).then(|| {
            ValidationError::new(
                "auth.password.enabled",
                "can be off only while auth.oidc is on",
            )
        });
        let password = &self.password;
        // 0 would let no password sign in: `enabled` is the switch for that.
        let attempts = [
            (
                "auth.password.tries",
                password.tries,
                Span::minutes(1),
                "at least 1 a minute, like 10/m",
            ),
            (
                "auth.password.hourly_tries",
                password.hourly_tries,
                Span::hours(1),
                "at least 1 an hour, like 100/h",
            ),
        ]
        .into_iter()
        .filter(|(_, limit, per, _)| limit.count() == 0 || limit.per() != *per)
        .map(|(key, _, _, expects)| ValidationError::new(key, expects));
        lifetime
            .into_iter()
            .chain(issuer)
            .chain(needs_oidc)
            .chain(attempts)
            .collect()
    }
}

impl AuthSettings {
    /// `auth.oidc` set and enabled.
    pub fn oidc_on(&self) -> bool {
        self.oidc.as_ref().is_some_and(|oidc| oidc.enabled)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-order" = ["enabled", "issuer", "client_id", "client_secret", "provider_name", "allowed_domains"]))]
pub struct OidcSettings {
    /// Sign in with the provider below.
    ///
    /// It turns on only with `server.public_url` set, and off only from a Session made with a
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
    fn a_sign_in_limit_is_at_least_1_and_keeps_its_period() {
        let refused = |minute: Frequency, hour: Frequency| -> Vec<String> {
            let settings = AuthSettings {
                password: PasswordSettings {
                    tries: minute,
                    hourly_tries: hour,
                    ..PasswordSettings::default()
                },
                ..AuthSettings::default()
            };
            settings.validate().into_iter().map(|e| e.field).collect()
        };
        let (minute, hour) = (Span::minutes(1), Span::hours(1));
        let both = ["auth.password.tries", "auth.password.hourly_tries"];
        assert_eq!(
            refused(Frequency::new(1, minute), Frequency::new(1, hour)),
            [""; 0]
        );
        assert_eq!(
            refused(Frequency::new(0, minute), Frequency::new(0, hour)),
            both
        );
        assert_eq!(
            refused(Frequency::new(10, hour), Frequency::new(100, minute)),
            both
        );
    }
}
