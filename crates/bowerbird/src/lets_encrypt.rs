//! Let's Encrypt: a certificate for the DNS name, asked for and renewed by the
//! `certificate` Schedule, proved by TLS-ALPN-01 on `server.listen` ([`crate::https`]). The
//! account and the certificate are Secrets; the last failure is a row, so its back-off holds
//! across restarts.

use std::fmt;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use bowerbird::server_settings::ServerSettings;
use bowerbird_core::certificate::{self, Validity};
use bowerbird_core::date;
use bowerbird_core::schedule::{RunCause, ScheduleName};
use bowerbird_core::store::{Store, StoreError, record};
use bowerbird_engine::schedules::{Outcome, Run, Schedules, Work, work};
use bowerbird_http::RequestTimeout;
use bowerbird_secrets::{Plaintext, SecretName, SecretUse, Secrets};
use bowerbird_settings::Live;
use bytes::Bytes;
use http_body_util::BodyExt as _;
use instant_acme::{
    Account, AuthorizationStatus, BodyWrapper, BytesResponse, ChallengeType, HttpClient,
    Identifier, NewAccount, NewOrder, Order, OrderStatus, RetryPolicy,
};
use rusqlite::OptionalExtension as _;
use rustls::crypto::CryptoProvider;
use rustls::pki_types::pem::PemObject as _;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::server::{ClientHello, ResolvesServerCert};
use rustls::sign::CertifiedKey;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The account's key, with the email it was made with.
pub(crate) const ACCOUNT: &str = "server.lets_encrypt.account";
/// The certificate chain and its key.
pub(crate) const CERTIFICATE: &str = "server.lets_encrypt.certificate";
/// What reads both, in `secret_list`.
pub(crate) const USE: &str = "lets_encrypt";

/// RFC 8737's protocol name: a TLS hello offering it asks for the challenge answer.
pub(crate) const ACME_TLS: &[u8] = b"acme-tls/1";

/// Back-off after `failures` in a row: an hour, doubling, at most a day. Let's Encrypt
/// allows 5 failed checks of a name an hour; this makes at most 5 the first day, then 1.
fn back_off(failures: u32) -> i64 {
    const HOUR: i64 = 3600;
    (HOUR << failures.saturating_sub(1).min(5)).min(24 * HOUR)
}

/// How long the check and the certificate are waited for. A check that cannot connect waits out
/// the server's connection timeout; giving up sooner shows "timed out" in place of its reason.
const POLL: RetryPolicy = RetryPolicy::new()
    .initial_delay(Duration::from_secs(1))
    .backoff(1.5)
    .timeout(Duration::from_secs(120));

/// Renewed when a third of the lifetime is left, as Let's Encrypt advises.
fn renew_at(validity: Validity) -> i64 {
    validity.not_after - (validity.not_after - validity.not_before) / 3
}

/// The state Settings > Advanced shows beside the switch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct CertificateState {
    pub state: CertificateWord,
    /// RFC 3339, UTC: when the certificate served now expires.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<String>,
    /// Why the last request failed; only while `failed`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

bowerbird_core::text_enum! {
    /// Where Let's Encrypt stands.
    pub enum CertificateWord ("certificate state") {
        /// `server.lets_encrypt` is off.
        Off = "off",
        /// Asking, or about to ask for the first certificate.
        Requesting = "requesting",
        /// A certificate for the DNS name is served.
        Active = "active",
        /// The last request failed; it is asked again after a back-off.
        Failed = "failed",
    }
}

/// The certificate served, and what it was issued for.
struct Served {
    name: String,
    validity: Validity,
    key: Arc<CertifiedKey>,
}

/// What `server.listen` answers a TLS hello with: the certificate, or the TLS-ALPN-01 answer
/// to a hello that asks for it.
pub(crate) struct Certificates {
    settings: Live<ServerSettings>,
    served: RwLock<Option<Served>>,
    answer: RwLock<Option<(String, Arc<CertifiedKey>)>>,
}

impl fmt::Debug for Certificates {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Certificates")
    }
}

impl Certificates {
    /// The switch is on: the listener tells TLS from plain HTTP.
    pub(crate) fn on(&self) -> bool {
        self.settings.get().lets_encrypt_name().is_some()
    }

    fn served_for(&self, name: &str) -> Option<Validity> {
        let served = self.served.read().ok()?;
        (served.as_ref()).and_then(|s| (s.name == name).then_some(s.validity))
    }

    /// `https://` and the DNS name, once its certificate is served: before that, HTTPS would answer
    /// nobody.
    pub(crate) fn https_origin(&self) -> Option<String> {
        let settings = self.settings.get();
        self.served_for(&settings.lets_encrypt_name()?)?;
        let url = url::Url::parse(settings.public_url.as_deref()?).ok()?;
        Some(url.origin().ascii_serialization())
    }

    fn serve(&self, served: Served) {
        if let Ok(mut slot) = self.served.write() {
            *slot = Some(served);
        }
    }

    fn answer(&self, answer: Option<(String, Arc<CertifiedKey>)>) {
        if let Ok(mut slot) = self.answer.write() {
            *slot = answer;
        }
    }
}

impl ResolvesServerCert for Certificates {
    fn resolve(&self, hello: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        let mut offered = hello.alpn().into_iter().flatten();
        if offered.any(|protocol| protocol == ACME_TLS) {
            let name = hello.server_name()?;
            let answer = self.answer.read().ok()?;
            let (asked, key) = answer.as_ref()?;
            return (asked == name).then(|| Arc::clone(key));
        }
        let served = self.served.read().ok()?;
        served.as_ref().map(|served| Arc::clone(&served.key))
    }
}

/// Where requests go: Let's Encrypt, or a test's stand-in.
#[derive(Clone)]
pub(crate) struct Acme {
    pub(crate) directory: String,
    pub(crate) client: Arc<dyn Fn() -> Box<dyn HttpClient> + Send + Sync>,
}

impl Acme {
    pub(crate) fn lets_encrypt(timeout: RequestTimeout) -> anyhow::Result<Self> {
        Self::at(instant_acme::LetsEncrypt::Production.url(), timeout)
    }

    pub(crate) fn at(directory: &str, timeout: RequestTimeout) -> anyhow::Result<Self> {
        let client = bowerbird_http::client_builder()?.build()?;
        Ok(Self {
            directory: directory.to_owned(),
            client: Arc::new(move || Box::new(Reqwest(client.clone(), timeout.clone()))),
        })
    }
}

/// Our one HTTP client, so no second TLS stack: the crate's default brings hyper-rustls.
struct Reqwest(reqwest::Client, RequestTimeout);

impl HttpClient for Reqwest {
    fn request(
        &self,
        request: http::Request<BodyWrapper<Bytes>>,
    ) -> Pin<Box<dyn Future<Output = Result<BytesResponse, instant_acme::Error>> + Send>> {
        let (client, timeout) = (self.0.clone(), self.1.get());
        Box::pin(async move {
            let (parts, body) = request.into_parts();
            let body = match body.collect().await {
                Ok(collected) => collected.to_bytes(),
                Err(never) => match never {},
            };
            let sent = client
                .request(parts.method, parts.uri.to_string())
                .headers(parts.headers)
                .body(body)
                .timeout(timeout)
                .send()
                .await
                .map_err(|error| instant_acme::Error::Other(Box::new(error)))?;
            Ok(BytesResponse::from(http::Response::from(sent)))
        })
    }
}

#[derive(Serialize, Deserialize)]
struct KeptAccount {
    email: String,
    /// `instant_acme::AccountCredentials`, which is not `Clone`.
    credentials: serde_json::Value,
}

#[derive(Serialize, Deserialize)]
struct KeptCertificate {
    name: String,
    /// PEM.
    key: String,
    /// PEM, the certificate first.
    chain: String,
}

impl KeptCertificate {
    fn served(&self) -> Result<Served, String> {
        let unusable = |what: &str| format!("Let's Encrypt sent an unusable certificate: {what}");
        let chain: Vec<CertificateDer<'static>> =
            CertificateDer::pem_slice_iter(self.chain.as_bytes())
                .collect::<Result<_, _>>()
                .map_err(|_| unusable("not PEM"))?;
        let first = chain.first().ok_or_else(|| unusable("empty"))?;
        let validity = certificate::validity(first).ok_or_else(|| unusable("no validity"))?;
        let key =
            PrivateKeyDer::from_pem_slice(self.key.as_bytes()).map_err(|_| unusable("key"))?;
        let key = CertifiedKey::from_der(chain, key, &provider())
            .map_err(|error| unusable(&error.to_string()))?;
        Ok(Served {
            name: self.name.clone(),
            validity,
            key: Arc::new(key),
        })
    }
}

pub(crate) fn provider() -> CryptoProvider {
    rustls::crypto::aws_lc_rs::default_provider()
}

/// The last failed request, kept until one succeeds.
#[derive(Debug, Serialize, Deserialize)]
struct Failure {
    #[serde(with = "date::stored")]
    at: i64,
    /// In a row.
    failures: u32,
    reason: String,
}

/// Gets and renews the certificate; one per process. Cheap to clone.
#[derive(Clone)]
pub(crate) struct LetsEncrypt(Arc<Inner>);

struct Inner {
    certificates: Arc<Certificates>,
    secrets: Secrets,
    store: Store,
    acme: Acme,
    requesting: AtomicBool,
}

/// Clears the TLS-ALPN-01 answer and the requesting mark when a request ends, however.
struct Requesting<'a>(&'a Inner);

impl Drop for Requesting<'_> {
    fn drop(&mut self) {
        self.0.certificates.answer(None);
        self.0.requesting.store(false, Ordering::Relaxed);
    }
}

impl LetsEncrypt {
    /// Serves the kept certificate from the start, if it is for the DNS name.
    pub(crate) fn new(
        settings: Live<ServerSettings>,
        secrets: Secrets,
        store: Store,
        acme: Acme,
    ) -> Self {
        let certificates = Arc::new(Certificates {
            settings,
            served: RwLock::new(None),
            answer: RwLock::new(None),
        });
        let kept = secret(CERTIFICATE).and_then(|name| secrets.get(&name, SecretUse::part(USE)));
        match kept.map(|kept| serde_json::from_str::<KeptCertificate>(kept.expose())) {
            Some(Ok(kept)) => match kept.served() {
                Ok(served) => certificates.serve(served),
                Err(error) => tracing::warn!(%error, "the kept Let's Encrypt certificate"),
            },
            // serde's error could quote the private key.
            Some(Err(_)) => tracing::warn!("the kept Let's Encrypt certificate cannot be read"),
            None => {}
        }
        Self(Arc::new(Inner {
            certificates,
            secrets,
            store,
            acme,
            requesting: AtomicBool::new(false),
        }))
    }

    pub(crate) fn certificates(&self) -> Arc<Certificates> {
        Arc::clone(&self.0.certificates)
    }

    pub(crate) fn settings(&self) -> Live<ServerSettings> {
        self.0.certificates.settings.clone()
    }

    /// The `certificate` Schedule's work.
    pub(crate) fn work(&self) -> Work {
        let lets_encrypt = self.clone();
        work(move |run: Run| {
            let lets_encrypt = lets_encrypt.clone();
            async move { lets_encrypt.run(run.started_at).await }
        })
    }

    /// Asks for a certificate when none is served for the DNS name or a third of its
    /// lifetime is left. No run skips the back-off after a failure, so neither a restart, the
    /// switch nor Run now adds a request.
    pub(crate) async fn run(&self, now: i64) -> Result<Outcome, String> {
        let inner = &self.0;
        let settings = inner.certificates.settings.get();
        let (Some(name), Some(email)) =
            (settings.lets_encrypt_name(), &settings.lets_encrypt_email)
        else {
            return Ok(Outcome::nothing_if(true, OFF_OUTCOME));
        };
        if let Some(validity) = inner.certificates.served_for(&name)
            && now < renew_at(validity)
        {
            let said = format!("valid until {}", day(validity.not_after));
            return Ok(Outcome::nothing_if(true, said));
        }
        let failed = self.failure().await.map_err(|error| error.to_string())?;
        if let Some(failed) = &failed
            && let until = failed.at + back_off(failed.failures)
            && now < until
        {
            return Ok(Outcome::waiting(until));
        }
        inner.requesting.store(true, Ordering::Relaxed);
        let requesting = Requesting(inner);
        let asked_for = self.request(&name, email).await;
        drop(requesting);
        let store = |failure: Option<Failure>| {
            inner.store.call(move |connection| {
                let transaction = connection.transaction()?;
                transaction.execute("DELETE FROM lets_encrypt_failure", [])?;
                if let Some(failure) = failure {
                    transaction.execute(
                        "INSERT INTO lets_encrypt_failure (id, body) VALUES (1, ?1)",
                        [record::encode(&failure)?],
                    )?;
                }
                transaction.commit()?;
                Ok(())
            })
        };
        match asked_for {
            Ok(validity) => {
                store(None).await.map_err(|error| error.to_string())?;
                Ok(Outcome::nothing_if(
                    false,
                    format!("certificate until {}", day(validity.not_after)),
                ))
            }
            Err(reason) => {
                let failures = failed.map_or(0, |failed| failed.failures) + 1;
                let failure = Failure {
                    at: now,
                    failures,
                    reason: reason.clone(),
                };
                store(Some(failure))
                    .await
                    .map_err(|error| error.to_string())?;
                Err(reason)
            }
        }
    }

    pub(crate) async fn state(&self) -> Result<CertificateState, StoreError> {
        let inner = &self.0;
        let Some(name) = inner.certificates.settings.get().lets_encrypt_name() else {
            return Ok(CertificateState {
                state: CertificateWord::Off,
                expires_at: None,
                reason: None,
            });
        };
        let served = inner.certificates.served_for(&name);
        let failed = self.failure().await?;
        let state = match (&failed, served) {
            _ if inner.requesting.load(Ordering::Relaxed) => CertificateWord::Requesting,
            (Some(_), _) => CertificateWord::Failed,
            (None, Some(_)) => CertificateWord::Active,
            (None, None) => CertificateWord::Requesting,
        };
        Ok(CertificateState {
            state,
            expires_at: served.map(|validity| date::timestamp(validity.not_after)),
            reason: failed
                .filter(|_| state == CertificateWord::Failed)
                .map(|failed| failed.reason),
        })
    }

    async fn failure(&self) -> Result<Option<Failure>, StoreError> {
        (self.0.store)
            .call(|connection| {
                let body: Option<String> = connection
                    .query_row("SELECT body FROM lets_encrypt_failure", [], |row| {
                        row.get(0)
                    })
                    .optional()?;
                body.map(|body| record::decode("lets_encrypt_failure", "1", &body))
                    .transpose()
            })
            .await
    }

    /// One order for `name`, answered on `server.listen`; the certificate is kept and served.
    async fn request(&self, name: &str, email: &str) -> Result<Validity, String> {
        let inner = &self.0;
        let account = self.account(email).await?;
        let identifiers = [Identifier::Dns(name.to_owned())];
        let new_order = NewOrder::new(&identifiers);
        let mut order = match account.new_order(&new_order).await {
            Err(error) if gone(&error) => {
                self.new_account(email).await?.new_order(&new_order).await
            }
            asked => asked,
        }
        .map_err(said)?;
        let mut authorizations = order.authorizations();
        while let Some(authorization) = authorizations.next().await {
            let mut authorization = authorization.map_err(said)?;
            if authorization.status == AuthorizationStatus::Valid {
                continue;
            }
            let mut challenge = (authorization.challenge(ChallengeType::TlsAlpn01))
                .ok_or("Let's Encrypt offered no TLS-ALPN-01 check")?;
            let digest = challenge.key_authorization().digest();
            inner
                .certificates
                .answer(Some((name.to_owned(), answer(name, digest.as_ref())?)));
            challenge.set_ready().await.map_err(said)?;
        }
        // The stand-in may check within `set_ready`; a real server checks after it.
        let mut status = order.refresh().await.map_err(said)?.status;
        if status == OrderStatus::Pending {
            status = (order.poll_ready(&POLL).await).map_err(said)?;
        }
        if status != OrderStatus::Ready {
            return Err(refused(&mut order).await);
        }
        let key = rcgen::KeyPair::generate().map_err(|error| error.to_string())?;
        let mut params =
            rcgen::CertificateParams::new(vec![name.to_owned()]).map_err(|e| e.to_string())?;
        params.distinguished_name = rcgen::DistinguishedName::new();
        let csr = params.serialize_request(&key).map_err(|e| e.to_string())?;
        order.finalize_csr(csr.der()).await.map_err(said)?;
        let chain = match order.certificate().await.map_err(said)? {
            Some(chain) => chain,
            None => (order.poll_certificate(&POLL).await).map_err(said)?,
        };
        let kept = KeptCertificate {
            name: name.to_owned(),
            key: key.serialize_pem(),
            chain,
        };
        let served = kept.served()?;
        let validity = served.validity;
        self.keep(CERTIFICATE, &kept).await?;
        inner.certificates.serve(served);
        Ok(validity)
    }

    /// The kept account, its contact moved to `email` if it changed; else a new one.
    async fn account(&self, email: &str) -> Result<Account, String> {
        let inner = &self.0;
        let kept = secret(ACCOUNT).and_then(|name| inner.secrets.get(&name, SecretUse::part(USE)));
        if let Some(Ok(kept)) = kept.map(|kept| serde_json::from_str::<KeptAccount>(kept.expose()))
        {
            let credentials = serde_json::from_value(kept.credentials.clone())
                // serde's error could quote the account's key.
                .map_err(|_| "the kept Let's Encrypt account cannot be read".to_owned())?;
            let account = Account::builder_with_http((inner.acme.client)())
                .from_credentials(credentials)
                .await
                .map_err(said)?;
            if kept.email != email {
                let without_email = |error| said(error).replace(email, "the email");
                match account.update_contacts(&[&format!("mailto:{email}")]).await {
                    Err(error) if gone(&error) => return self.new_account(email).await,
                    updated => updated.map_err(without_email)?,
                }
                let moved = KeptAccount {
                    email: email.to_owned(),
                    ..kept
                };
                self.keep(ACCOUNT, &moved).await?;
            }
            return Ok(account);
        }
        self.new_account(email).await
    }

    /// A new account for `email`, kept in place of any other.
    async fn new_account(&self, email: &str) -> Result<Account, String> {
        let without_email = |error| said(error).replace(email, "the email");
        let inner = &self.0;
        let contact = format!("mailto:{email}");
        // Turning the switch on is agreeing to Let's Encrypt's subscriber agreement.
        let new = NewAccount {
            contact: &[&contact],
            terms_of_service_agreed: true,
            only_return_existing: false,
        };
        let directory = inner.acme.directory.clone();
        let (account, credentials) = (Account::builder_with_http((inner.acme.client)())
            .create(&new, directory, None)
            .await)
            .map_err(without_email)?;
        let kept = KeptAccount {
            email: email.to_owned(),
            credentials: serde_json::to_value(&credentials).map_err(|e| e.to_string())?,
        };
        self.keep(ACCOUNT, &kept).await?;
        Ok(account)
    }

    async fn keep(&self, name: &str, value: &impl Serialize) -> Result<(), String> {
        let name = secret(name).ok_or("an invalid secret name")?;
        let value = serde_json::to_string(value).map_err(|error| error.to_string())?;
        (self.0.secrets.set(name, Plaintext::new(value)).await).map_err(|error| error.to_string())
    }
}

/// The server no longer knows the kept account: without a new one every request is refused.
fn gone(error: &instant_acme::Error) -> bool {
    matches!(error, instant_acme::Error::Api(problem)
        if problem.r#type.as_deref() == Some("urn:ietf:params:acme:error:accountDoesNotExist"))
}

/// `certificate`'s outcome while `server.lets_encrypt` is off.
pub(crate) const OFF_OUTCOME: &str = "off";

fn secret(name: &str) -> Option<SecretName> {
    SecretName::try_new(name).ok()
}

pub(crate) fn own_secrets() -> Vec<(SecretName, &'static str)> {
    [ACCOUNT, CERTIFICATE]
        .into_iter()
        .filter_map(secret)
        .map(|name| (name, USE))
        .collect()
}

fn day(seconds: i64) -> String {
    date::date(seconds.div_euclid(86_400))
}

/// Let's Encrypt's own words for a refusal, as the switch shows them.
fn said(error: instant_acme::Error) -> String {
    match error {
        instant_acme::Error::Api(problem) => match problem.detail.clone() {
            Some(detail) => detail,
            None => problem.to_string(),
        },
        other => other.to_string(),
    }
}

/// Why the order went invalid: the first check's error.
async fn refused(order: &mut Order) -> String {
    let mut authorizations = order.authorizations();
    while let Some(Ok(mut authorization)) = authorizations.next().await {
        let Ok(state) = authorization.refresh().await else {
            continue;
        };
        if let Some(problem) = state.challenges.iter().find_map(|c| c.error.as_ref()) {
            return problem
                .detail
                .clone()
                .unwrap_or_else(|| problem.to_string());
        }
    }
    "Let's Encrypt refused the order".to_owned()
}

/// RFC 8737's answer: a self-signed certificate for `name` holding the key authorization's
/// digest.
fn answer(name: &str, digest: &[u8]) -> Result<Arc<CertifiedKey>, String> {
    let failed = |error: rcgen::Error| error.to_string();
    let mut params = rcgen::CertificateParams::new(vec![name.to_owned()]).map_err(failed)?;
    params.custom_extensions = vec![rcgen::CustomExtension::new_acme_identifier(digest)];
    let key = rcgen::KeyPair::generate().map_err(failed)?;
    let certificate = params.self_signed(&key).map_err(failed)?;
    let key = PrivateKeyDer::try_from(key.serialize_der()).map_err(str::to_owned)?;
    // Not `from_der`: its key check parses the certificate with webpki, which refuses the
    // critical `acmeIdentifier`.
    let key = (provider().key_provider.load_private_key(key)).map_err(|error| error.to_string())?;
    Ok(Arc::new(CertifiedKey::new(
        vec![certificate.der().clone()],
        key,
    )))
}

/// Calls `run` at start while `server.lets_encrypt` is on, and each time a save turns it on.
pub(crate) async fn run_when_on<F: Future<Output = ()>>(
    mut settings: Live<ServerSettings>,
    run: impl Fn() -> F,
) {
    let mut was = false;
    loop {
        let on = settings.get().lets_encrypt_name().is_some();
        if on && !was {
            run().await;
        }
        was = on;
        if !settings.changed().await {
            return;
        }
    }
}

/// [`run_when_on`] running `certificate`.
pub(crate) async fn certificate_when_on(settings: Live<ServerSettings>, schedules: Schedules) {
    run_when_on(settings, || async {
        let run = schedules.run_for(ScheduleName::Certificate, RunCause::LetsEncryptOn);
        if let Err(error) = run.await {
            tracing::warn!(%error, "running certificate for Let's Encrypt turned on");
        }
    })
    .await;
}

#[cfg(test)]
mod stand_in;
#[cfg(test)]
mod tests;
