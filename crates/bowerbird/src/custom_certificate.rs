//! The custom certificate: a certificate and key another tool gets and renews, served on
//! the one port ([`crate::https`]). Both files are checked at a save and read again every minute;
//! a pair that fails the checks leaves the last good one in use.
//!
//! The key is the exception to invariant 9: another tool's file, never typed in. Bowerbird never
//! stores, shows or logs it, and no refusal quotes a file.

use std::fmt;
use std::io::{ErrorKind, Read as _};
use std::path::Path;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use bowerbird::server_settings::{CertificateFiles, ServerSettings};
use bowerbird_config::config::{Joint, JointCheck, JointSave, SaveFieldError};
use bowerbird_config::{Live, SettingsSection as _};
use bowerbird_core::certificate::{self, Validity};
use bowerbird_core::store::Store;
use bowerbird_core::{Caller, EventBus, Nudge, OperationError, date};
use bowerbird_titles::warning;
use rustls::crypto::CryptoProvider;
use rustls::pki_types::pem::PemObject as _;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName};
use rustls::server::{ClientHello, ParsedCertificate, ResolvesServerCert};
use rustls::sign::CertifiedKey;
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::{Map, Value};

use crate::warning_checks;

/// How soon a renewed certificate is served.
const EVERY: Duration = Duration::from_secs(60);

/// Far above any chain; a path to something else is not read whole.
const MAX_BYTES: u64 = 1024 * 1024;

/// The state Settings > Advanced shows under the switch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct CertificateState {
    pub state: CertificateWord,
    /// RFC 3339, UTC: when the certificate served now expires.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<bowerbird_core::Timestamp>")]
    pub expires_at: Option<String>,
    /// Why the files cannot be used; only while `failed`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The certificate in the files has ended, and `reason` says that.
    pub ended: bool,
    /// What is served meanwhile; only while `failed`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effect: Option<String>,
}

bowerbird_core::text_enum! {
    /// Where `server.custom_certificate` stands.
    pub enum CertificateWord ("certificate state") {
        /// It is off, or lacks a setting it needs.
        Off = "off",
        /// The files are served.
        Active = "active",
        /// The files cannot be used, and are read again every minute. The last good certificate is
        /// still served.
        Failed = "failed",
    }
}

/// What a TLS hello is answered with.
pub(crate) struct Certificates {
    settings: Live<ServerSettings>,
    served: RwLock<Option<Usable>>,
}

impl fmt::Debug for Certificates {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Certificates")
    }
}

impl Certificates {
    /// The custom certificate is on: the listener tells TLS from plain HTTP.
    pub(crate) fn on(&self) -> bool {
        self.settings.get().certificate_files().is_some()
    }

    fn served(&self) -> Option<Usable> {
        self.served.read().ok()?.clone()
    }

    fn serve(&self, usable: Option<Usable>) {
        if let Ok(mut slot) = self.served.write() {
            *slot = usable;
        }
    }

    /// `https://` and the DNS name, once a certificate is served: before that, HTTPS would answer
    /// nobody.
    pub(crate) fn https_origin(&self) -> Option<String> {
        let settings = self.settings.get();
        settings.certificate_files()?;
        self.served()?;
        let url = url::Url::parse(settings.public_url.as_deref()?).ok()?;
        Some(url.origin().ascii_serialization())
    }
}

impl ResolvesServerCert for Certificates {
    fn resolve(&self, _: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        self.served().map(|served| served.key)
    }
}

pub(crate) fn provider() -> CryptoProvider {
    rustls::crypto::aws_lc_rs::default_provider()
}

fn day(seconds: i64) -> String {
    date::day_words(seconds.div_euclid(86_400))
}

/// What a [`Refusal`] is about, so its reason stands at that field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    Certificate,
    /// The certificate, against the host of `server.public_url`.
    Host,
    Key,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Refusal {
    part: Part,
    reason: String,
}

fn refusal(part: Part, reason: impl Into<String>) -> Refusal {
    let reason = reason.into();
    Refusal { part, reason }
}

/// A chain and its key that belong together and cover the host.
#[derive(Debug, Clone)]
struct Usable {
    validity: Validity,
    key: Arc<CertifiedKey>,
}

/// Both files, checked but for the dates, which are [`not_in_time`]'s. Blocks on file I/O.
fn read(files: &CertificateFiles) -> Result<Usable, Vec<Refusal>> {
    let of = |part, path: &Path| contents(path).map_err(|reason| refusal(part, reason));
    match (
        of(Part::Certificate, &files.certificate),
        of(Part::Key, &files.key),
    ) {
        (Ok(chain), Ok(key)) => usable(&chain, &key, &files.host),
        (chain, key) => Err(chain.err().into_iter().chain(key.err()).collect()),
    }
}

fn contents(path: &Path) -> Result<Vec<u8>, &'static str> {
    let unreadable = |error: std::io::Error| match error.kind() {
        ErrorKind::NotFound => "no such file",
        _ => "cannot be read",
    };
    // Asked before the open, which waits on a pipe until something writes to it.
    if !std::fs::metadata(path).map_err(unreadable)?.is_file() {
        return Err("not a file");
    }
    let mut held = Vec::new();
    let file = std::fs::File::open(path).map_err(unreadable)?;
    (file.take(MAX_BYTES + 1).read_to_end(&mut held)).map_err(unreadable)?;
    if u64::try_from(held.len()).is_ok_and(|length| length > MAX_BYTES) {
        return Err("larger than 1 MB");
    }
    Ok(held)
}

/// `chain` and `key`, both PEM, for `host`: every reason they cannot be served.
fn usable(chain: &[u8], key: &[u8], host: &str) -> Result<Usable, Vec<Refusal>> {
    let (chain, key) = match (certificates(chain), private_key(key)) {
        (Ok(chain), Ok(key)) => (chain, key),
        (chain, key) => return Err(chain.err().into_iter().chain(key.err()).collect()),
    };
    let mut refused = Vec::new();
    if !covers(&chain.0, host) {
        refused.push(refusal(Part::Host, format!("does not cover {host}")));
    }
    let (chain, validity) = chain;
    match CertifiedKey::from_der(chain, key, &provider()) {
        Ok(key) if refused.is_empty() => {
            return Ok(Usable {
                validity,
                key: Arc::new(key),
            });
        }
        Ok(_) => {}
        Err(rustls::Error::InconsistentKeys(_)) => {
            refused.push(refusal(Part::Key, "not the key of this certificate"));
        }
        Err(_) => refused.push(refusal(Part::Key, "a kind of key that cannot be used")),
    }
    Err(refused)
}

/// Why a certificate is not valid at `now`.
fn not_in_time(validity: Validity, now: i64) -> Option<Refusal> {
    let reason = if now < validity.not_before {
        format!("not valid until {}", day(validity.not_before))
    } else if now >= validity.not_after {
        format!("ended on {}", day(validity.not_after))
    } else {
        return None;
    };
    Some(refusal(Part::Certificate, reason))
}

/// A tenth of the lifetime is left: a tool that works has renewed long before.
fn ends_soon(validity: Validity, now: i64) -> bool {
    let left = validity.not_after - now;
    left > 0 && left <= (validity.not_after - validity.not_before) / 10
}

type Chain = Vec<CertificateDer<'static>>;

/// The chain, every certificate in it readable, and when its first is valid.
fn certificates(pem: &[u8]) -> Result<(Chain, Validity), Refusal> {
    let refused = |reason: &str| refusal(Part::Certificate, reason);
    let unreadable = || refused("holds a certificate that cannot be read");
    let chain: Chain = CertificateDer::pem_slice_iter(pem)
        .collect::<Result<_, _>>()
        .map_err(|_| unreadable())?;
    let first = (chain.first()).ok_or_else(|| refused("holds no PEM certificate"))?;
    for certificate in &chain {
        ParsedCertificate::try_from(certificate).map_err(|_| unreadable())?;
    }
    let validity = certificate::validity(first).ok_or_else(unreadable)?;
    Ok((chain, validity))
}

fn covers(chain: &[CertificateDer<'static>], host: &str) -> bool {
    let parsed = chain.first().map(ParsedCertificate::try_from);
    let (Some(Ok(first)), Ok(name)) = (parsed, ServerName::try_from(host)) else {
        return false;
    };
    rustls::client::verify_server_name(&first, &name).is_ok()
}

fn private_key(pem: &[u8]) -> Result<PrivateKeyDer<'static>, Refusal> {
    let holds = |text: &str| pem.windows(text.len()).any(|part| part == text.as_bytes());
    // PKCS #8's own label, and the header the older formats carry.
    if holds("BEGIN ENCRYPTED PRIVATE KEY") || holds("Proc-Type: 4,ENCRYPTED") {
        return Err(refusal(Part::Key, "locked with a password"));
    }
    PrivateKeyDer::from_pem_slice(pem).map_err(|_| refusal(Part::Key, "holds no PEM private key"))
}

fn server_in(values: &Map<String, Value>) -> ServerSettings {
    let section = values.get(ServerSettings::KEY).cloned();
    (section.and_then(|section| serde_json::from_value(section).ok())).unwrap_or_default()
}

/// Refuses a save that turns the custom certificate on, or changes its files or the address it is
/// for, unless the files can be served. A save about something else reads nothing.
pub(crate) fn joint_check() -> JointCheck {
    Arc::new(|save: JointSave| {
        Box::pin(async move {
            // A token's is refused already: the answer must not tell it which files exist.
            if matches!(save.caller, Caller::Token { .. }) {
                return Ok(Joint::default());
            }
            let before = server_in(&save.before).certificate_files();
            let after = server_in(&save.after).certificate_files();
            let Some(files) = after.filter(|after| before.as_ref() != Some(after)) else {
                return Ok(Joint::default());
            };
            let only_the_host = before.is_some_and(|before| {
                (&before.certificate, &before.key) == (&files.certificate, &files.key)
            });
            let now = date::now_seconds();
            let refused = bowerbird_core::blocking(move || match read(&files) {
                Ok(usable) => not_in_time(usable.validity, now).into_iter().collect(),
                Err(refused) => refused,
            })
            .await?;
            let refused = (refused.into_iter())
                .map(|Refusal { part, reason }| {
                    let field = match part {
                        Part::Host if only_the_host => "server.public_url",
                        Part::Certificate | Part::Host => {
                            "server.custom_certificate.certificate_path"
                        }
                        Part::Key => "server.custom_certificate.key_path",
                    };
                    let reason = match part {
                        Part::Host if only_the_host => format!("the certificate {reason}"),
                        _ => reason,
                    };
                    SaveFieldError::new(None, None, field, reason)
                })
                .collect();
            Ok(Joint {
                refused,
                ..Joint::default()
            })
        })
    })
}

/// What is served while the files cannot be used.
const LAST_GOOD: &str = "the last good certificate is still in use";
const OUT_OF_TIME: &str = "browsers warn before they open Bowerbird";
const PLAIN: &str = "served over plain HTTP";

/// Why the files cannot be used, and what is served meanwhile.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Failure {
    reason: String,
    ended: bool,
    effect: &'static str,
}

/// What the page and the Warnings say of the files last read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Said {
    failed: Option<Failure>,
    /// When the certificate in use ends, once that is soon.
    ending: Option<String>,
}

/// Reads the files into [`Certificates`]; one per process. Cheap to clone.
#[derive(Clone)]
pub(crate) struct CustomCertificate(Arc<Inner>);

struct Inner {
    certificates: Arc<Certificates>,
    store: Store,
    bus: EventBus,
    /// The files last read, `None` while it is off, and what came of it.
    last: Mutex<(Option<CertificateFiles>, Said)>,
}

impl CustomCertificate {
    /// Serves the files from the start. Blocks on file I/O.
    pub(crate) fn new(settings: Live<ServerSettings>, store: Store, bus: EventBus) -> Self {
        let certificates = Arc::new(Certificates {
            settings,
            served: RwLock::default(),
        });
        let custom = Self(Arc::new(Inner {
            certificates,
            store,
            bus,
            last: Mutex::default(),
        }));
        custom.load(date::now_seconds());
        custom
    }

    pub(crate) fn certificates(&self) -> Arc<Certificates> {
        Arc::clone(&self.0.certificates)
    }

    /// Reads the files once. Blocks on file I/O.
    fn load(&self, now: i64) {
        let certificates = &self.0.certificates;
        let files = certificates.settings.get().certificate_files();
        let said = match &files {
            Some(files) => {
                let failed = match read(files) {
                    Ok(usable) => {
                        let late = not_in_time(usable.validity, now);
                        let ended = usable.validity.not_after <= now;
                        // One that has run out is served all the same: plain HTTP would send
                        // passwords in the clear. It takes the place of no valid one.
                        let better = (certificates.served())
                            .is_some_and(|served| not_in_time(served.validity, now).is_none());
                        if late.is_none() || !better {
                            certificates.serve(Some(usable));
                        }
                        late.map(|refusal| (refusal.reason, ended))
                    }
                    Err(refused) => {
                        let reasons: Vec<String> = (refused.into_iter())
                            .map(|Refusal { part, reason }| match part {
                                Part::Key => format!("key: {reason}"),
                                Part::Certificate | Part::Host => {
                                    format!("certificate: {reason}")
                                }
                            })
                            .collect();
                        Some((reasons.join("; "), false))
                    }
                };
                let effect = match certificates.served() {
                    None => PLAIN,
                    Some(served) if not_in_time(served.validity, now).is_some() => OUT_OF_TIME,
                    Some(_) => LAST_GOOD,
                };
                let failed = failed.map(|(reason, ended)| Failure {
                    reason,
                    ended,
                    effect,
                });
                let ending = (certificates.served())
                    .filter(|served| ends_soon(served.validity, now))
                    .map(|served| format!("ends on {}", day(served.validity.not_after)));
                Said { failed, ending }
            }
            None => {
                certificates.serve(None);
                Said::default()
            }
        };
        if let Ok(mut last) = self.0.last.lock() {
            *last = (files, said);
        }
    }

    fn last(&self) -> (Option<CertificateFiles>, Said) {
        (self.0.last.lock()).map_or_else(|_| Default::default(), |last| last.clone())
    }

    /// [`load`](Self::load) off the async threads, telling the pages of a renewed certificate.
    async fn reload(&self) -> Result<(), OperationError> {
        let custom = self.clone();
        let ended = self.ends();
        bowerbird_core::blocking(move || custom.load(date::now_seconds())).await?;
        if self.ends() != ended {
            self.0.bus.nudge(Nudge::Certificate);
        }
        Ok(())
    }

    /// Makes the Warnings match what was last read.
    async fn warn(&self) -> anyhow::Result<()> {
        let Said { failed, ending } = self.last().1;
        let failed = failed.map(|Failure { reason, effect, .. }| format!("{effect}; {reason}"));
        warning_checks::store_and_publish(&self.0.store, &self.0.bus, move |connection| {
            warning::certificate(connection, failed.as_deref(), ending.as_deref())
        })
        .await
    }

    /// Reads the files every minute and after each save, for as long as Bowerbird runs.
    pub(crate) async fn run(self) {
        let mut settings = self.0.certificates.settings.clone();
        let mut told = None;
        loop {
            let said = self.last().1;
            if told.as_ref() != Some(&said) {
                match self.warn().await {
                    Ok(()) => told = Some(said),
                    Err(error) => tracing::warn!(%error, "warning of the custom certificate"),
                }
            }
            tokio::select! {
                changed = settings.changed() => if !changed { return },
                () = tokio::time::sleep(EVERY) => {}
            }
            if let Err(error) = self.reload().await {
                tracing::warn!(error = %error.message, "reading the custom certificate");
            }
        }
    }

    /// When the certificate served now ends.
    fn ends(&self) -> Option<i64> {
        let served = self.0.certificates.served();
        served.map(|served| served.validity.not_after)
    }

    pub(crate) async fn state(&self) -> Result<CertificateState, OperationError> {
        let certificates = &self.0.certificates;
        let Some(files) = certificates.settings.get().certificate_files() else {
            return Ok(CertificateState {
                state: CertificateWord::Off,
                expires_at: None,
                reason: None,
                ended: false,
                effect: None,
            });
        };
        // A page asks as soon as its save is written, before `run` has seen it.
        if self.last().0 != Some(files) {
            self.reload().await?;
        }
        let failed = self.last().1.failed;
        Ok(CertificateState {
            state: match failed {
                Some(_) => CertificateWord::Failed,
                None => CertificateWord::Active,
            },
            expires_at: self.ends().map(date::timestamp),
            ended: (failed.as_ref()).is_some_and(|failed| failed.ended),
            effect: (failed.as_ref()).map(|failed| failed.effect.to_owned()),
            reason: failed.map(|failed| failed.reason),
        })
    }
}

#[cfg(test)]
mod tests;
