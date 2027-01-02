//! TLS from certificate files. Getting and renewing them is left to an ACME client; the relay
//! reads them at start.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use rustls::ServerConfig;
use rustls::pki_types::pem::PemObject as _;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use tokio_rustls::TlsAcceptor;

use crate::config::Tls;

#[derive(Debug, thiserror::Error)]
pub enum TlsError {
    #[error("tls.{key}: cannot read {path}: {source}")]
    Read {
        key: &'static str,
        path: String,
        source: std::io::Error,
    },
    #[error("tls.cert_file: no PEM certificate in {0}")]
    NoCertificate(String),
    #[error("tls.key_file: no PEM private key in {0}")]
    NoKey(String),
    #[error("tls: cannot use the certificate and key: {0}")]
    Unusable(rustls::Error),
}

pub async fn acceptor(tls: &Tls) -> Result<TlsAcceptor, TlsError> {
    let certs = read("cert_file", &tls.cert_file).await?;
    let certs: Vec<CertificateDer<'static>> = CertificateDer::pem_slice_iter(&certs)
        .collect::<Result<_, _>>()
        .ok()
        .filter(|c: &Vec<_>| !c.is_empty())
        .ok_or_else(|| TlsError::NoCertificate(tls.cert_file.display().to_string()))?;
    let key = read("key_file", &tls.key_file).await?;
    let key = PrivateKeyDer::from_pem_slice(&key)
        .map_err(|_| TlsError::NoKey(tls.key_file.display().to_string()))?;
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let mut config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(TlsError::Unusable)?
        .with_no_client_auth()
        .with_single_cert(certs, key)
        .map_err(TlsError::Unusable)?;
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(TlsAcceptor::from(Arc::new(config)))
}

/// When the certificate in `cert_file` is valid, in Unix seconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Validity {
    pub not_before: u64,
    pub not_after: u64,
}

/// A renewal comes every 60 days or so under ACME; 14 days left means one was missed.
const RENEW_WARNING: Duration = Duration::from_secs(14 * 86_400);

impl Validity {
    /// A line for the log when the certificate is not valid now or soon will not be. Only
    /// a file that cannot be read stops the start: an expired one may still serve a client
    /// that does not check, and a renewal followed by a restart fixes it.
    pub fn warning(&self, now: Duration) -> Option<String> {
        let now = now.as_secs();
        if now < self.not_before {
            return Some(format!(
                "tls.cert_file: the certificate is not valid until {}",
                date(self.not_before)
            ));
        }
        if now >= self.not_after {
            return Some(format!(
                "tls.cert_file: the certificate expired on {}; renew it and restart",
                date(self.not_after)
            ));
        }
        (self.not_after - now < RENEW_WARNING.as_secs()).then(|| {
            format!(
                "tls.cert_file: the certificate expires on {}; renew it and restart",
                date(self.not_after)
            )
        })
    }
}

/// The first certificate's validity: the one served to clients.
pub async fn validity(tls: &Tls) -> Result<Validity, TlsError> {
    let pem = read("cert_file", &tls.cert_file).await?;
    let unreadable = || TlsError::NoCertificate(tls.cert_file.display().to_string());
    let first = CertificateDer::pem_slice_iter(&pem)
        .next()
        .and_then(Result::ok)
        .ok_or_else(unreadable)?;
    let validity = bowerbird_metadata_api::metadata_types::certificate::validity(first.as_ref());
    let unix = |seconds: i64| u64::try_from(seconds).ok();
    validity
        .and_then(|v| {
            Some(Validity {
                not_before: unix(v.not_before)?,
                not_after: unix(v.not_after)?,
            })
        })
        .ok_or_else(unreadable)
}

fn date(unix: u64) -> String {
    bowerbird_metadata_api::metadata_types::date::date(i64::try_from(unix / 86_400).unwrap_or(0))
}

async fn read(key: &'static str, path: &Path) -> Result<Vec<u8>, TlsError> {
    tokio::fs::read(path)
        .await
        .map_err(|source| TlsError::Read {
            key,
            path: path.display().to_string(),
            source,
        })
}
