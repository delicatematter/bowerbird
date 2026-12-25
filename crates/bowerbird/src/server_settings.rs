use std::net::SocketAddr;

use bowerbird_core::{Mode, ValidationError, url_field};
use bowerbird_settings::{Need, SettingsSection};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::observability::LogLevel;

/// How this process is reached and what it tells about itself.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(extend("x-order" = ["public_url", "lets_encrypt", "lets_encrypt_email", "listen", "mode", "log_level", "metrics"]))]
pub struct ServerSettings {
    /// The address people open Bowerbird at.
    ///
    /// Like `https://bowerbird.example.com`. Without it, agents cannot use MCP login and
    /// `auth.oidc` cannot be turned on. Its `/sign-in` is the address to allow at the OIDC
    /// provider. Only a signed-in person changes it, never a Token.
    #[schemars(example = "https://bowerbird.example")]
    pub public_url: Option<String>,
    /// An HTTPS certificate from Let's Encrypt.
    pub lets_encrypt: LetsEncryptSettings,
    /// The email of the Let's Encrypt account.
    ///
    /// Only a signed-in person changes it, never a Token.
    #[schemars(example = "you@example.com")]
    pub lets_encrypt_email: Option<String>,
    /// The address and port to serve pages, REST and MCP on.
    #[schemars(example = "127.0.0.1:7979")]
    pub listen: SocketAddr,
    /// In Shadow, Bowerbird chooses Releases but fetches nothing.
    pub mode: Mode,
    /// The lowest level Bowerbird writes to its own log.
    pub log_level: LogLevel,
    /// What a Prometheus scraper reads.
    pub metrics: MetricsSettings,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct MetricsSettings {
    /// Serve `/metrics` for a Prometheus scraper.
    ///
    /// Off, `/metrics` answers 404.
    pub enabled: bool,
}

/// On, so a scraper set up before the switch keeps working.
impl Default for MetricsSettings {
    fn default() -> Self {
        Self { enabled: true }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct LetsEncryptSettings {
    /// Get an HTTPS certificate from Let's Encrypt.
    ///
    /// On, Bowerbird gets one for the DNS name in `public_url`, serves HTTPS with it on `listen`
    /// and renews it. Let's Encrypt checks the name on port 443, which must reach `listen`. If
    /// empty, on while `lets_encrypt_email` is set. Only a signed-in person changes it, never a
    /// Token.
    // Not a plain bool: a build before this key stored the email alone, and that meant on.
    pub enabled: Option<bool>,
}

impl Default for ServerSettings {
    fn default() -> Self {
        Self {
            public_url: None,
            lets_encrypt: LetsEncryptSettings::default(),
            lets_encrypt_email: None,
            listen: SocketAddr::from(([127, 0, 0, 1], 7979)),
            mode: Mode::default(),
            log_level: LogLevel::default(),
            metrics: MetricsSettings::default(),
        }
    }
}

impl SettingsSection for ServerSettings {
    const KEY: &'static str = "server";
    const RESTART: &'static [(&'static str, &'static str)] = &[
        ("mode", "Shadow is read once at start"),
        ("public_url", "Built once at start"),
    ];
    const PINNED: &'static [(&'static str, &'static str)] = &[("listen", "could leave no way in")];

    fn validate(&self) -> Vec<ValidationError> {
        (self.public_url.as_deref())
            .and_then(|url| url_field::check("server.public_url", url, None))
            .into_iter()
            .collect()
    }

    fn needs(&self) -> Vec<Need> {
        self.lets_encrypt_need().into_iter().collect()
    }
}

impl ServerSettings {
    fn lets_encrypt_on(&self) -> bool {
        let email = self.lets_encrypt_email.as_deref().unwrap_or_default();
        (self.lets_encrypt.enabled).unwrap_or(!email.is_empty())
    }

    /// The DNS name Let's Encrypt certifies: `public_url`'s host, while Let's Encrypt is on.
    pub fn lets_encrypt_name(&self) -> Option<String> {
        if !self.lets_encrypt_on() || self.lets_encrypt_need().is_some() {
            return None;
        }
        dns_name(self.public_url.as_deref()?)
    }

    fn lets_encrypt_need(&self) -> Option<Need> {
        if !self.lets_encrypt_on() {
            return None;
        }
        let Some(url) = self.public_url.as_deref() else {
            return Some(Need::new(
                "server.public_url",
                "cannot be empty while server.lets_encrypt is on",
            ));
        };
        if dns_name(url).is_none() {
            return Some(Need {
                key: "server.public_url".to_owned(),
                refusal: ValidationError::new(
                    "server.lets_encrypt.enabled",
                    "needs server.public_url at https:// and a DNS name, not an IP address",
                ),
            });
        }
        let email = self.lets_encrypt_email.as_deref().unwrap_or_default();
        match email.split_once('@') {
            Some((name, domain)) if !name.is_empty() && domain.contains('.') => None,
            _ => Some(Need::new(
                "server.lets_encrypt_email",
                "an email, like you@example.com",
            )),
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

#[cfg(test)]
mod tests {
    use super::*;

    const NAMED: &str = "https://bowerbird.example.com";
    const EMAIL: &str = "you@example.com";

    fn settings(
        enabled: Option<bool>,
        public_url: Option<&str>,
        email: Option<&str>,
    ) -> ServerSettings {
        ServerSettings {
            public_url: public_url.map(str::to_owned),
            lets_encrypt: LetsEncryptSettings { enabled },
            lets_encrypt_email: email.map(str::to_owned),
            ..ServerSettings::default()
        }
    }

    #[test]
    fn lets_encrypt_needs_an_https_dns_name_and_an_email() {
        let on = Some(true);
        for (public_url, email, refused) in [
            (Some(NAMED), Some(EMAIL), None),
            (None, Some(EMAIL), Some("server.public_url")),
            (
                Some("http://bowerbird.example.com"),
                Some(EMAIL),
                Some("server.lets_encrypt.enabled"),
            ),
            (
                Some("https://192.0.2.1"),
                Some(EMAIL),
                Some("server.lets_encrypt.enabled"),
            ),
            (
                Some("https://localhost"),
                Some(EMAIL),
                Some("server.lets_encrypt.enabled"),
            ),
            (Some(NAMED), None, Some("server.lets_encrypt_email")),
            (Some(NAMED), Some(""), Some("server.lets_encrypt_email")),
            (Some(NAMED), Some("you"), Some("server.lets_encrypt_email")),
            (
                Some(NAMED),
                Some("you@example"),
                Some("server.lets_encrypt_email"),
            ),
            (
                Some(NAMED),
                Some("@example.com"),
                Some("server.lets_encrypt_email"),
            ),
        ] {
            let errors = settings(on, public_url, email).needs();
            let fields: Vec<&str> = errors
                .iter()
                .map(|need| need.refusal.field.as_str())
                .collect();
            assert_eq!(fields, Vec::from_iter(refused), "{public_url:?} {email:?}");
            let off = settings(Some(false), public_url, email).needs();
            assert!(off.is_empty(), "off: {public_url:?} {email:?}");
        }
    }

    /// With no switch stored, an email alone is on: so an older build saved it.
    #[test]
    fn the_switch_decides_lets_encrypt_and_without_one_the_email_does() {
        for (enabled, email, on) in [
            (None, Some(EMAIL), true),
            (None, None, false),
            (None, Some(""), false),
            (Some(true), Some(EMAIL), true),
            (Some(false), Some(EMAIL), false),
        ] {
            let name = settings(enabled, Some(NAMED), email).lets_encrypt_name();
            let expected = on.then_some("bowerbird.example.com");
            assert_eq!(name.as_deref(), expected, "{enabled:?} {email:?}");
        }
    }
}
