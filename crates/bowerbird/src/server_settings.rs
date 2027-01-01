use std::net::SocketAddr;
use std::path::PathBuf;

use bowerbird_core::{Mode, ValidationError, url_field};
use bowerbird_settings::{Need, SettingsSection};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::observability::LogLevel;

/// How this process is reached and what it tells about itself.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(extend("x-order" = ["public_url", "custom_certificate", "listen", "mode", "log_level", "metrics"]))]
pub struct ServerSettings {
    /// The address people open Bowerbird at.
    ///
    /// Like `https://bowerbird.example.com`. Without it, agents cannot use MCP login and
    /// `auth.provider` cannot be OIDC. Its `/sign-in` is the address to allow at the OIDC
    /// provider. Only a signed-in person changes it, never a token.
    #[schemars(example = "https://bowerbird.example")]
    pub public_url: Option<String>,
    /// HTTPS on `listen`, with a certificate another tool renews.
    pub custom_certificate: CustomCertificateSettings,
    /// The address and port to serve pages, REST and MCP on.
    #[schemars(example = "127.0.0.1:7979")]
    pub listen: SocketAddr,
    /// In shadow, Bowerbird chooses releases but fetches nothing.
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

/// The one key that is not typed in and sealed (invariant 9), accepted knowingly: it is another
/// tool's file, renewed there with nobody at the page. Only its path is a setting. Bowerbird never
/// stores, shows or logs the key.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(extend("x-order" = ["enabled", "certificate_path", "key_path"]))]
pub struct CustomCertificateSettings {
    /// Serve HTTPS with the two files.
    ///
    /// It needs `public_url` at `https://`, both files, and a certificate that covers the host.
    /// Plain HTTP is then redirected to HTTPS. Off, `listen` serves plain HTTP. Only a signed-in
    /// person changes it, never a token.
    pub enabled: bool,
    /// The file with the certificate, then its issuers, as PEM.
    ///
    /// Read again every minute, so a renewed one needs no restart. Only a signed-in person changes
    /// it, never a token.
    #[schemars(example = "/certificates/fullchain.pem")]
    pub certificate_path: Option<PathBuf>,
    /// The file with its private key, as PEM without a password.
    ///
    /// Read again every minute with the certificate, and never stored, shown or logged. Only a
    /// signed-in person changes it, never a token.
    #[schemars(example = "/certificates/privkey.pem")]
    pub key_path: Option<PathBuf>,
}

impl Default for ServerSettings {
    fn default() -> Self {
        Self {
            public_url: None,
            custom_certificate: CustomCertificateSettings::default(),
            listen: SocketAddr::from(([127, 0, 0, 1], 7979)),
            mode: Mode::default(),
            log_level: LogLevel::default(),
            metrics: MetricsSettings::default(),
        }
    }
}

impl SettingsSection for ServerSettings {
    const KEY: &'static str = "server";
    const REQUIRED: &'static [&'static str] = &["mode"];
    const RESTART: &'static [(&'static str, &'static str)] = &[
        ("mode", "Shadow is read once at start"),
        ("public_url", "Built once at start"),
    ];
    const PINNED: &'static [(&'static str, &'static str)] = &[("listen", "could leave no way in")];

    fn validate(&self) -> Vec<ValidationError> {
        let url = (self.public_url.as_deref())
            .and_then(|url| url_field::check("server.public_url", url, None));
        let custom = &self.custom_certificate;
        let paths = [
            (
                "certificate_path",
                &custom.certificate_path,
                "fullchain.pem",
            ),
            ("key_path", &custom.key_path, "privkey.pem"),
        ];
        // An empty one is a need, not a fault.
        let relative = (paths.into_iter()).filter_map(|(key, path, example)| {
            let path = path.as_ref()?;
            (!path.as_os_str().is_empty() && !path.is_absolute()).then(|| {
                ValidationError::new(
                    format!("server.custom_certificate.{key}"),
                    format!("an absolute path, like /certificates/{example}"),
                )
            })
        });
        url.into_iter().chain(relative).collect()
    }

    fn needs(&self) -> Vec<Need> {
        let mut needs: Vec<Need> = self.certificate_need().into_iter().collect();
        if self.custom_certificate.enabled {
            let custom = &self.custom_certificate;
            let paths = [
                ("certificate_path", &custom.certificate_path),
                ("key_path", &custom.key_path),
            ];
            for (key, path) in paths {
                if path.as_ref().is_none_or(|path| path.as_os_str().is_empty()) {
                    let key = format!("server.custom_certificate.{key}");
                    needs.push(Need::new(key, "required"));
                }
            }
        }
        needs
    }
}

/// The two files of `server.custom_certificate`, and the host they are for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CertificateFiles {
    pub host: String,
    pub certificate: PathBuf,
    pub key: PathBuf,
}

impl ServerSettings {
    /// The custom certificate's files, while it is on and lacks no setting.
    pub fn certificate_files(&self) -> Option<CertificateFiles> {
        if !self.custom_certificate.enabled || !self.needs().is_empty() {
            return None;
        }
        let custom = &self.custom_certificate;
        Some(CertificateFiles {
            host: https_host(self.public_url.as_deref()?)?,
            certificate: custom.certificate_path.clone()?,
            key: custom.key_path.clone()?,
        })
    }

    /// What `server.public_url` lacks for the custom certificate.
    fn certificate_need(&self) -> Option<Need> {
        if !self.custom_certificate.enabled {
            return None;
        }
        match self.public_url.as_deref() {
            None => Some(Need::new(
                "server.public_url",
                "cannot be empty while server.custom_certificate is on",
            )),
            Some(public_url) if https_host(public_url).is_none() => Some(Need {
                key: "server.public_url".to_owned(),
                refusal: ValidationError::new(
                    "server.custom_certificate.enabled",
                    "needs server.public_url at https://",
                ),
            }),
            Some(_) => None,
        }
    }
}

/// An https URL's host, as a certificate names it: an IPv6 address without its brackets.
fn https_host(url: &str) -> Option<String> {
    let url = url::Url::parse(url).ok()?;
    if url.scheme() != "https" {
        return None;
    }
    Some(match url.host()? {
        url::Host::Domain(name) => name.to_owned(),
        url::Host::Ipv4(address) => address.to_string(),
        url::Host::Ipv6(address) => address.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAMED: &str = "https://bowerbird.example.com";

    fn refused(settings: &ServerSettings) -> Vec<String> {
        (settings.needs().into_iter())
            .map(|need| need.refusal.field)
            .collect()
    }

    #[test]
    fn a_custom_certificate_needs_an_https_address_and_both_paths() {
        const CERTIFICATE: &str = "server.custom_certificate.certificate_path";
        const KEY: &str = "server.custom_certificate.key_path";
        let (chain, key) = (Some("/c/chain.pem"), Some("/c/key.pem"));
        for (public_url, chain, key, host, fields) in [
            (
                Some(NAMED),
                chain,
                key,
                Some("bowerbird.example.com"),
                &[][..],
            ),
            (Some("https://nas:8443"), chain, key, Some("nas"), &[]),
            (
                Some("https://192.0.2.1"),
                chain,
                key,
                Some("192.0.2.1"),
                &[],
            ),
            (
                Some("https://[2001:db8::1]"),
                chain,
                key,
                Some("2001:db8::1"),
                &[],
            ),
            (
                Some("http://nas"),
                chain,
                key,
                None,
                &["server.custom_certificate.enabled"],
            ),
            (None, chain, key, None, &["server.public_url"]),
            (Some(NAMED), None, key, None, &[CERTIFICATE]),
            (Some(NAMED), chain, Some(""), None, &[KEY]),
            (Some(NAMED), None, None, None, &[CERTIFICATE, KEY]),
        ] {
            let mut on = ServerSettings {
                public_url: public_url.map(str::to_owned),
                custom_certificate: CustomCertificateSettings {
                    enabled: true,
                    certificate_path: chain.map(PathBuf::from),
                    key_path: key.map(PathBuf::from),
                },
                ..ServerSettings::default()
            };
            assert_eq!(refused(&on), fields, "{public_url:?} {chain:?} {key:?}");
            let files = on.certificate_files().map(|files| files.host);
            assert_eq!(files.as_deref(), host, "{public_url:?} {chain:?} {key:?}");
            on.custom_certificate.enabled = false;
            assert!(refused(&on).is_empty(), "off: {public_url:?}");
            assert_eq!(on.certificate_files(), None, "off: {public_url:?}");
        }
    }
}
