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
    parse_validity(first.as_ref()).ok_or_else(unreadable)
}

/// One DER element: its tag, its content and what follows it.
fn element(input: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (&tag, rest) = input.split_first()?;
    let (&first, rest) = rest.split_first()?;
    let (length, rest) = if first < 0x80 {
        (usize::from(first), rest)
    } else {
        let count = usize::from(first & 0x7f);
        if count == 0 || count > 4 || rest.len() < count {
            return None;
        }
        let length = rest[..count]
            .iter()
            .fold(0usize, |n, &b| (n << 8) | usize::from(b));
        (length, &rest[count..])
    };
    (rest.len() >= length).then(|| (tag, &rest[..length], &rest[length..]))
}

/// RFC 5280 section 4.1: Certificate holds TBSCertificate, which holds an optional version,
/// the serial, the signature algorithm, the issuer, then the validity.
fn parse_validity(der: &[u8]) -> Option<Validity> {
    const SEQUENCE: u8 = 0x30;
    let (SEQUENCE, certificate, _) = element(der)? else {
        return None;
    };
    let (SEQUENCE, mut tbs, _) = element(certificate)? else {
        return None;
    };
    if tbs.first() == Some(&0xa0) {
        tbs = element(tbs)?.2;
    }
    for _ in 0..3 {
        tbs = element(tbs)?.2;
    }
    let (SEQUENCE, validity, _) = element(tbs)? else {
        return None;
    };
    let (before_tag, before, rest) = element(validity)?;
    let (after_tag, after, _) = element(rest)?;
    Some(Validity {
        not_before: time(before_tag, before)?,
        not_after: time(after_tag, after)?,
    })
}

/// UTCTime (`YYMMDDHHMMSSZ`) or GeneralizedTime (`YYYYMMDDHHMMSSZ`) to Unix seconds.
fn time(tag: u8, bytes: &[u8]) -> Option<u64> {
    let text = std::str::from_utf8(bytes).ok()?.strip_suffix('Z')?;
    let (year, rest) = match (tag, text.len()) {
        (0x17, 12) => {
            let yy: i64 = text.get(..2)?.parse().ok()?;
            (if yy < 50 { 2000 + yy } else { 1900 + yy }, &text[2..])
        }
        (0x18, 14) => (text.get(..4)?.parse().ok()?, &text[4..]),
        _ => return None,
    };
    let field = |i: usize| -> Option<i64> { rest.get(i..i + 2)?.parse().ok() };
    let (month, day) = (field(0)?, field(2)?);
    let seconds = field(4)? * 3600 + field(6)? * 60 + field(8)?;
    // Howard Hinnant's days-from-civil.
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    u64::try_from(days * 86_400 + seconds).ok()
}

fn date(unix: u64) -> String {
    let days = i64::try_from(unix / 86_400).unwrap_or(0) + 719_468;
    let era = days.div_euclid(146_097);
    let doe = days - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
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
