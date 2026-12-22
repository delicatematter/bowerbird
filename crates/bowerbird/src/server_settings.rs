use std::net::SocketAddr;

use bowerbird_core::{Mode, ValidationError, url_field};
use bowerbird_settings::SettingsSection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::observability::LogLevel;

/// How this process is reached and what it tells about itself.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(extend("x-order" = ["public_url", "lets_encrypt_email", "listen", "mode", "log_level", "metrics"]))]
pub struct ServerSettings {
    /// The address people open Bowerbird at.
    ///
    /// Like `https://bowerbird.example.com`. Without it, agents cannot use MCP login and
    /// `auth.oidc` cannot be turned on. Its `/sign-in` is the address to allow at the OIDC
    /// provider. Only a signed-in person changes it, never a Token.
    #[schemars(example = "https://bowerbird.example")]
    pub public_url: Option<String>,
    /// The email of the Let's Encrypt account.
    ///
    /// Set, Bowerbird gets a certificate for the DNS name in `public_url`, serves HTTPS with it on
    /// `listen` and renews it. Let's Encrypt checks the name on port 443, which must reach
    /// `listen`. Only a signed-in person changes it, never a Token.
    #[schemars(example = "you@example.com")]
    pub lets_encrypt_email: Option<String>,
    /// The address and port to serve pages, REST and MCP on.
    #[schemars(example = "127.0.0.1:7979")]
    pub listen: SocketAddr,
    /// In Shadow, Bowerbird chooses Releases but fetches nothing.
    pub mode: Mode,
    /// The lowest level Bowerbird writes to its own log.
    pub log_level: LogLevel,
    /// Serve `/metrics` for a Prometheus scraper.
    ///
    /// Off, `/metrics` answers 404.
    pub metrics: bool,
}

/// Metrics on, so a scraper set up before the switch keeps working.
impl Default for ServerSettings {
    fn default() -> Self {
        Self {
            public_url: None,
            lets_encrypt_email: None,
            listen: SocketAddr::from(([127, 0, 0, 1], 7979)),
            mode: Mode::default(),
            log_level: LogLevel::default(),
            metrics: true,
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
            .chain(self.lets_encrypt_refused())
            .collect()
    }
}

impl ServerSettings {
    /// The DNS name Let's Encrypt certifies: `public_url`'s host, while `lets_encrypt_email` is
    /// set.
    pub fn lets_encrypt_name(&self) -> Option<String> {
        self.lets_encrypt_email.as_ref()?;
        dns_name(self.public_url.as_deref()?)
    }

    fn lets_encrypt_refused(&self) -> Option<ValidationError> {
        let email = self.lets_encrypt_email.as_deref()?;
        let refused =
            |message: &str| Some(ValidationError::new("server.lets_encrypt_email", message));
        let Some(url) = self.public_url.as_deref() else {
            return Some(ValidationError::new(
                "server.public_url",
                "cannot be empty while server.lets_encrypt_email is on",
            ));
        };
        if dns_name(url).is_none() {
            return refused(
                "needs server.public_url at https:// and a DNS name, not an IP address",
            );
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lets_encrypt_needs_an_https_dns_name_and_an_email() {
        let refusal = |public_url: Option<&str>, email: &str| {
            let settings = ServerSettings {
                public_url: public_url.map(str::to_owned),
                lets_encrypt_email: Some(email.to_owned()),
                ..ServerSettings::default()
            };
            let errors = settings.validate();
            let key = match public_url {
                Some(_) => "server.lets_encrypt_email",
                None => "server.public_url",
            };
            assert!(errors.iter().all(|e| e.field == key), "{errors:?}");
            errors.first().map(|e| e.message.clone())
        };
        let named = "https://bowerbird.example.com";
        assert_eq!(refusal(Some(named), "you@example.com"), None);
        let without = refusal(None, "you@example.com").unwrap_or_default();
        assert!(without.contains("server.lets_encrypt_email"), "{without}");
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
        let settings = ServerSettings {
            public_url: Some(named.to_owned()),
            lets_encrypt_email: Some("you@example.com".to_owned()),
            ..ServerSettings::default()
        };
        let name = settings.lets_encrypt_name();
        assert_eq!(name.as_deref(), Some("bowerbird.example.com"));
    }
}
