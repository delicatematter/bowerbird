use bowerbird_core::address_filter::AddressFilter;
use bowerbird_core::{Frequency, Span, ValidationError, url_field};
use bowerbird_secrets::SecretName;
use bowerbird_settings::{Need, SettingsSection};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use url::Url;

use crate::auth::AuthError;
use crate::proxy::LoadBalancer;
use crate::user::Email;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(extend("x-order" = ["password", "provider", "oidc", "google_iap", "cloudflare_access", "pomerium", "aws", "allowed_emails", "allowed_domains", "token_lifetime"]))]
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
    /// Where people sign in, beside the password.
    ///
    /// OIDC needs `server.public_url`. For the others, a proxy in front of Bowerbird signs people
    /// in, and Bowerbird checks its signature. Leaving a provider needs a session made with a
    /// password.
    pub provider: SignInProvider,
    /// Sign in with Google, Authentik or another OpenID provider.
    pub oidc: Option<OidcSettings>,
    /// Google IAP signs people in.
    pub google_iap: GoogleIapSettings,
    /// Cloudflare Access signs people in.
    pub cloudflare_access: CloudflareAccessSettings,
    /// Pomerium signs people in.
    pub pomerium: PomeriumSettings,
    /// An AWS Application Load Balancer signs people in.
    pub aws: AwsSettings,
    /// The emails the provider may sign in, each written whole.
    ///
    /// Someone signs in with an email listed here or at a domain in `allowed_domains`, and gets
    /// an account here the first time. With both empty nobody does, so a provider is chosen only
    /// with one of them filled in.
    #[schemars(example = ["ada@example.com"])]
    pub allowed_emails: Vec<String>,
    /// The domains whose emails the provider may all sign in.
    ///
    /// Like `example.com`. A public one, such as `gmail.com`, is refused: anyone can get an email
    /// there.
    #[schemars(example = ["example.com"])]
    pub allowed_domains: Vec<String>,
}

/// Exactly one: OIDC and a proxy never sign in together.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SignInProvider {
    #[default]
    #[schemars(title = "None")]
    None,
    #[schemars(title = "OIDC")]
    Oidc,
    #[schemars(title = "Google IAP")]
    GoogleIap,
    #[schemars(title = "Cloudflare Access")]
    CloudflareAccess,
    #[schemars(title = "Pomerium")]
    Pomerium,
    #[schemars(title = "AWS")]
    Aws,
}

/// The fields a chosen proxy cannot run without are `required` of a save, and may be missing at a
/// start (`needs`).
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct GoogleIapSettings {
    /// The JWT audience code Google shows for the app.
    ///
    /// In Google Cloud: IAP, the menu of the app, Get JWT audience code.
    #[serde(skip_serializing_if = "String::is_empty")]
    #[schemars(example = "/projects/123456789012/global/backendServices/9876543210")]
    pub audience: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(extend("x-order" = ["team", "audience"]))]
pub struct CloudflareAccessSettings {
    /// The team's name: what stands before `.cloudflareaccess.com`.
    #[serde(skip_serializing_if = "String::is_empty")]
    #[schemars(example = "example".to_owned())]
    pub team: String,
    /// The AUD tag of the Access application.
    #[serde(skip_serializing_if = "String::is_empty")]
    #[schemars(example = "4714c1358e65fe4b408ad6d432a5f878f08194bdb4752441fd56faefa9b2b6f2".to_owned())]
    pub audience: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct PomeriumSettings {
    /// The address Pomerium serves Bowerbird at.
    ///
    /// Bowerbird reads the signing keys there. It must start with `https://` unless Pomerium runs
    /// on this machine.
    #[serde(skip_serializing_if = "String::is_empty")]
    #[schemars(example = "https://bowerbird.example.com")]
    pub url: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct AwsSettings {
    /// The ARN of the Application Load Balancer.
    ///
    /// Only that load balancer's signature signs in. Sign out works with its default cookie name,
    /// `AWSELBAuthSessionCookie`, only.
    #[serde(skip_serializing_if = "String::is_empty")]
    #[schemars(
        example = "arn:aws:elasticloadbalancing:us-east-1:123456789012:loadbalancer/app/example/50dc6c495c0c9188"
    )]
    pub load_balancer: String,
}

impl Default for AuthSettings {
    fn default() -> Self {
        Self {
            token_lifetime: Span::days(90),
            password: PasswordSettings::default(),
            provider: SignInProvider::None,
            oidc: None,
            google_iap: GoogleIapSettings::default(),
            cloudflare_access: CloudflareAccessSettings::default(),
            pomerium: PomeriumSettings::default(),
            aws: AwsSettings::default(),
            allowed_emails: Vec::new(),
            allowed_domains: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(extend("x-order" = ["enabled", "tries", "hourly_tries"]))]
pub struct PasswordSettings {
    /// Sign in with an email and password.
    ///
    /// It turns off only while `auth.provider` is set, and only for someone signed in through
    /// that provider.
    /// Stored passwords are kept: turned on again, they sign in again.
    pub enabled: bool,
    /// Password sign-ins a minute, for everyone together.
    ///
    /// Right and wrong ones count. Over it, each is refused until one fits again: at 10/m, one
    /// each 6 s. A provider has no limit.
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

const BUILT: &str = "Built once at start";

impl SettingsSection for AuthSettings {
    const KEY: &'static str = "auth";
    const RESTART: &'static [(&'static str, &'static str)] = &[
        ("provider", BUILT),
        ("oidc", BUILT),
        ("google_iap", BUILT),
        ("cloudflare_access", BUILT),
        ("pomerium", BUILT),
        ("aws", BUILT),
    ];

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
        let emails = (self.allowed_emails.iter().enumerate())
            .filter(|(_, email)| email.parse::<Email>().is_err())
            .map(|(index, _)| {
                ValidationError::new(
                    format!("auth.allowed_emails.{index}"),
                    "a whole email, like ada@example.com",
                )
            });
        lifetime
            .into_iter()
            .chain(issuer)
            .chain(self.proxy_errors())
            .chain(emails)
            .chain(attempts)
            .collect()
    }

    fn needs(&self) -> Vec<Need> {
        let missing = (self.required().into_iter())
            .filter(|(_, value)| value.is_empty())
            .map(|(key, _)| Need::new(key, "required"));
        // Else no one could sign in: see `Auth::password_sign_in`.
        let no_other_way =
            (!self.password.enabled && self.provider == SignInProvider::None).then(|| Need {
                key: "auth.provider".to_owned(),
                refusal: ValidationError::new(
                    "auth.password.enabled",
                    "can be off only with a sign-in provider",
                ),
            });
        missing.chain(no_other_way).collect()
    }
}

impl AuthSettings {
    /// What the chosen provider cannot run without.
    fn required(&self) -> Vec<(&'static str, &str)> {
        match self.provider {
            SignInProvider::None => Vec::new(),
            SignInProvider::Oidc => {
                let of = |read: fn(&OidcSettings) -> &str| self.oidc.as_ref().map_or("", read);
                vec![
                    ("auth.oidc.issuer", of(|oidc| &oidc.issuer)),
                    ("auth.oidc.client_id", of(|oidc| &oidc.client_id)),
                ]
            }
            SignInProvider::GoogleIap => {
                vec![("auth.google_iap.audience", &self.google_iap.audience)]
            }
            SignInProvider::CloudflareAccess => vec![
                ("auth.cloudflare_access.team", &self.cloudflare_access.team),
                (
                    "auth.cloudflare_access.audience",
                    &self.cloudflare_access.audience,
                ),
            ],
            SignInProvider::Pomerium => vec![("auth.pomerium.url", &self.pomerium.url)],
            SignInProvider::Aws => vec![("auth.aws.load_balancer", &self.aws.load_balancer)],
        }
    }

    /// The chosen provider holds what it cannot run without.
    pub(crate) fn runs(&self) -> bool {
        self.required().iter().all(|(_, value)| !value.is_empty())
    }

    pub fn oidc_on(&self) -> bool {
        self.provider == SignInProvider::Oidc
    }

    fn proxy_errors(&self) -> Vec<ValidationError> {
        let audience = &self.google_iap.audience;
        let google = (!audience.is_empty() && !audience.starts_with("/projects/")).then(|| {
            ValidationError::new(
                "auth.google_iap.audience",
                "the audience code from Google, starting /projects/",
            )
        });
        let CloudflareAccessSettings { team, audience } = &self.cloudflare_access;
        // It becomes a host name.
        let label = |c: char| c.is_ascii_alphanumeric() || c == '-';
        let team = (!team.chars().all(label)).then(|| {
            ValidationError::new(
                "auth.cloudflare_access.team",
                "the name before .cloudflareaccess.com",
            )
        });
        let tag = (!audience.chars().all(|c| c.is_ascii_hexdigit())).then(|| {
            ValidationError::new(
                "auth.cloudflare_access.audience",
                "the AUD tag: digits and the letters a to f",
            )
        });
        let url = &self.pomerium.url;
        let pomerium = (!url.is_empty())
            .then(|| pomerium_error("auth.pomerium.url", url))
            .flatten();
        let arn = &self.aws.load_balancer;
        let aws = (!arn.is_empty() && LoadBalancer::parse(arn).is_none()).then(|| {
            ValidationError::new(
                "auth.aws.load_balancer",
                "an Application Load Balancer's ARN, starting arn:aws:elasticloadbalancing:",
            )
        });
        [google, team, tag, pomerium, aws]
            .into_iter()
            .flatten()
            .collect()
    }

    fn emails(&self) -> impl Iterator<Item = Email> {
        (self.allowed_emails.iter()).filter_map(|email| email.parse().ok())
    }

    /// A public one, stored by an older build, lets nobody in.
    fn domains(&self) -> impl Iterator<Item = String> {
        (self.allowed_domains.iter())
            .map(|domain| compared(domain))
            .filter(|domain| !domain.is_empty() && !PUBLIC_DOMAINS.contains(&domain.as_str()))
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
        self.emails().next().is_some() || self.domains().next().is_some()
    }

    /// Refuses an email the provider vouched for that neither list lets in.
    pub(crate) fn lets_in(&self, email: &Email) -> Result<(), AuthError> {
        if !self.allows_someone() {
            return Err(AuthError::Refused(
                "No one may sign in this way yet: auth.allowed_emails and auth.allowed_domains \
                 are empty."
                    .into(),
            ));
        }
        let allowed = self.emails().any(|allowed| allowed == *email)
            || self.domains().any(|domain| domain == email.domain());
        if allowed {
            return Ok(());
        }
        Err(AuthError::NotAllowed(email.clone()))
    }
}

fn pomerium_error(key: &str, value: &str) -> Option<ValidationError> {
    url_field::check(key, value, None).or_else(|| {
        let url = Url::parse(value).ok()?;
        let why = if url.scheme() != "https" && !crate::mcp_login::loopback(&url) {
            "an https:// address, or an http:// one on this machine"
        } else {
            AddressFilter::WEBHOOK.refused_host(&url)?
        };
        Some(ValidationError::new(key, why))
    })
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
// `issuer` and `client_id` are required of a save, and may be missing at a start (`needs`).
#[schemars(extend("x-order" = ["issuer", "client_id", "client_secret", "provider_name"], "required" = ["issuer", "client_id", "client_secret"]))]
pub struct OidcSettings {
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

    /// Either list is enough: allowed emails and allowed domains work together.
    #[test]
    fn an_email_signs_in_by_either_list_and_nobody_by_two_empty_ones() {
        const LISTED: &str = concat!("ada@", "gmail.com");
        let (emails, domains) = (&[" Ada@Example.org"][..], &["@Example.com"][..]);
        for (emails, domains, email, expected) in [
            (emails, domains, "ada@example.org", true),
            (emails, domains, "bob@example.com", true),
            (emails, domains, "bob@example.org", false),
            (emails, &[], "ada@example.org", true),
            (emails, &[], "bob@example.com", false),
            (&[], domains, "bob@example.com", true),
            (&[], domains, "bob@sub.example.com", false),
            (&[], &[], "ada@example.org", false),
            (&[LISTED], &["Gmail.com"], LISTED, true),
            (emails, &["Gmail.com"], concat!("bob@", "gmail.com"), false),
            (&[" "], &["", "@"], "ada@example.org", false),
        ] {
            let settings = AuthSettings {
                allowed_emails: emails.iter().map(ToString::to_string).collect(),
                allowed_domains: domains.iter().map(ToString::to_string).collect(),
                ..AuthSettings::default()
            };
            let got = settings.lets_in(&email.parse().unwrap()).is_ok();
            assert_eq!(got, expected, "{emails:?} {domains:?} {email}");
        }
    }

    #[test]
    fn a_proxys_wrong_setting_is_refused_by_its_key() {
        let refused = |key: &str, value: &str| {
            let mut settings = AuthSettings::default();
            let at = match key {
                "auth.google_iap.audience" => &mut settings.google_iap.audience,
                "auth.cloudflare_access.team" => &mut settings.cloudflare_access.team,
                "auth.cloudflare_access.audience" => &mut settings.cloudflare_access.audience,
                "auth.pomerium.url" => &mut settings.pomerium.url,
                _ => &mut settings.aws.load_balancer,
            };
            *at = value.to_owned();
            let fields: Vec<_> = settings.validate().into_iter().map(|e| e.field).collect();
            assert!(fields.is_empty() || fields == [key], "{key}: {fields:?}");
            !fields.is_empty()
        };
        for (key, good, wrong) in [
            (
                "auth.google_iap.audience",
                &["/projects/1/apps/example"][..],
                &["example"][..],
            ),
            (
                "auth.cloudflare_access.team",
                &["example-1"],
                &["example.cloudflareaccess.com", "example/x"],
            ),
            (
                "auth.cloudflare_access.audience",
                &["4714c135"],
                &["example"],
            ),
            (
                "auth.pomerium.url",
                &[
                    "https://bowerbird.example.com",
                    "http://localhost:8443",
                    "https://[fd00::5]",
                ],
                &[
                    "http://bowerbird.example.com",
                    "https://[fe80::1]",
                    "example",
                ],
            ),
            (
                "auth.aws.load_balancer",
                &["arn:aws:elasticloadbalancing:us-east-1:1:loadbalancer/app/example/2"],
                &["example"],
            ),
        ] {
            for value in good {
                assert!(!refused(key, value), "{key}: {value}");
            }
            for value in wrong {
                assert!(refused(key, value), "{key}: {value}");
            }
        }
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
