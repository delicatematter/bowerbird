use bowerbird_core::{Frequency, Span, ValidationError, url_field};
use bowerbird_secrets::SecretName;
use bowerbird_settings::{Need, SettingsSection};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::user::Email;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(extend("x-order" = ["password", "oidc", "token_lifetime"]))]
pub struct AuthSettings {
    /// How long a new token lasts.
    ///
    /// An agent's token, and one added without a lifetime of its own. One with `metrics` alone
    /// never ends.
    ///
    /// Like all of `auth`, only a signed-in person changes it, never a token.
    pub token_lifetime: Span,
    /// Sign in with an email and password.
    pub password: PasswordSettings,
    /// Sign in with Google, Authentik or another OpenID provider.
    ///
    /// Anyone `allowed_emails` or `allowed_domains` lets in gets an account here the first time.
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
    /// It turns off only while `auth.oidc` is on, and only from a session made through OIDC.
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
        let set = self.oidc.as_ref().filter(|oidc| !oidc.issuer.is_empty());
        let issuer = set.and_then(|oidc| {
            url_field::check(
                "auth.oidc.issuer",
                &oidc.issuer,
                Some("auth.oidc.client_secret"),
            )
        });
        let lifetime = self
            .token_lifetime
            .is_zero()
            .then(|| ValidationError::new("auth.token_lifetime", "a length of time over 0"));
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
        let emails = (self.oidc.iter())
            .flat_map(|oidc| oidc.allowed_emails.iter().enumerate())
            .filter(|(_, email)| email.parse::<Email>().is_err())
            .map(|(index, _)| {
                ValidationError::new(
                    format!("auth.oidc.allowed_emails.{index}"),
                    "a whole email, like ada@example.com",
                )
            });
        lifetime
            .into_iter()
            .chain(issuer)
            .chain(emails)
            .chain(attempts)
            .collect()
    }

    fn needs(&self) -> Vec<Need> {
        let on = self.oidc.as_ref().filter(|oidc| oidc.enabled);
        let missing = on.into_iter().flat_map(|oidc| {
            [
                ("auth.oidc.issuer", &oidc.issuer),
                ("auth.oidc.client_id", &oidc.client_id),
            ]
        });
        let missing = missing
            .filter(|(_, value)| value.is_empty())
            .map(|(key, _)| Need::new(key, "required"));
        // Else no one could sign in: see `Auth::password_sign_in`.
        let no_other_way = (!self.password.enabled && on.is_none()).then(|| Need {
            key: "auth.oidc.enabled".to_owned(),
            refusal: ValidationError::new(
                "auth.password.enabled",
                "can be off only while auth.oidc is on",
            ),
        });
        missing.chain(no_other_way).collect()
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
// `issuer` and `client_id` are required of a save, and may be missing at a start (`needs`).
#[schemars(extend("x-order" = ["enabled", "issuer", "client_id", "client_secret", "provider_name", "allowed_emails", "allowed_domains"], "required" = ["issuer", "client_id", "client_secret"]))]
pub struct OidcSettings {
    /// Sign in with the provider below.
    ///
    /// It turns on only with `server.public_url` set, and off only from a session made with a
    /// password. Off keeps the provider's settings. A block stored without it reads as on, so
    /// an older build's OIDC keeps signing in.
    #[serde(default = "on")]
    pub enabled: bool,
    /// The provider's issuer URL, like `https://accounts.google.com`.
    ///
    /// It must start with `https://` unless the provider runs on this machine.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    #[schemars(example = "https://accounts.google.com")]
    pub issuer: String,
    /// The client ID the provider gave you.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    #[schemars(example = "bowerbird".to_owned())]
    pub client_id: String,
    /// The client secret the provider gave you.
    pub client_secret: SecretName,
    /// The name on the sign-in button.
    #[serde(default = "default_provider_name")]
    #[schemars(example = "Google".to_owned())]
    pub provider_name: String,
    /// The emails that may sign in, each written whole.
    ///
    /// Someone signs in with an email listed here or at a domain in `allowed_domains`. With both
    /// empty nobody does, so OIDC turns on only with one of them filled in.
    #[serde(default)]
    #[schemars(example = ["ada@example.com"])]
    pub allowed_emails: Vec<String>,
    /// The domains whose emails may all sign in.
    ///
    /// Like `example.com`. A public one, such as `gmail.com`, is refused: anyone can get an email
    /// there.
    #[serde(default)]
    #[schemars(example = ["example.com"])]
    pub allowed_domains: Vec<String>,
}

impl OidcSettings {
    /// On, and holding what it cannot run without.
    pub(crate) fn runs(&self) -> bool {
        self.enabled && !self.issuer.is_empty() && !self.client_id.is_empty()
    }

    /// `allowed_emails` as sign-in compares them.
    pub(crate) fn emails(&self) -> Vec<Email> {
        (self.allowed_emails.iter())
            .filter_map(|email| email.parse().ok())
            .collect()
    }

    /// `allowed_domains` as sign-in compares them. A public one, stored by an older build, lets
    /// nobody in.
    pub(crate) fn domains(&self) -> Vec<String> {
        (self.allowed_domains.iter())
            .map(|domain| compared(domain))
            .filter(|domain| !domain.is_empty() && !PUBLIC_DOMAINS.contains(&domain.as_str()))
            .collect()
    }

    /// The public mail domains in `allowed_domains`, each with its index. A save refuses them.
    pub fn public_domains(&self) -> Vec<(usize, String)> {
        (self.allowed_domains.iter())
            .map(|domain| compared(domain))
            .enumerate()
            .filter(|(_, domain)| PUBLIC_DOMAINS.contains(&domain.as_str()))
            .collect()
    }

    /// Whether either list names anyone.
    pub fn allows_someone(&self) -> bool {
        !self.emails().is_empty() || !self.domains().is_empty()
    }
}

/// Anyone can get an email at these.
const PUBLIC_DOMAINS: [&str; 16] = [
    "gmail.com",
    "googlemail.com",
    "outlook.com",
    "hotmail.com",
    "live.com",
    "yahoo.com",
    "icloud.com",
    "me.com",
    "proton.me",
    "protonmail.com",
    "aol.com",
    "gmx.com",
    "gmx.net",
    "mail.com",
    "yandex.com",
    "zoho.com",
];

fn compared(domain: &str) -> String {
    domain.trim().trim_start_matches('@').to_lowercase()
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
