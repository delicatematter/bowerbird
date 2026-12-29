use std::fmt;

use aws_lc_rs::digest::{SHA256, digest};
use aws_lc_rs::encoding::{AsDer as _, PublicKeyX509Der};
use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair as _};
use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use bowerbird_secrets::Plaintext;
use schemars::JsonSchema;
use serde::Serialize;

/// The header a request's signature is in.
pub const SIGNATURE_HEADER: &str = "x-bb-sig";

/// This install's key over every webhook: ECDSA on P-256.
pub struct WebhookKey(EcdsaKeyPair);

impl fmt::Debug for WebhookKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("WebhookKey(..)")
    }
}

/// Says nothing of the key itself.
#[derive(Debug, thiserror::Error)]
pub enum KeyError {
    #[error("the webhook signing key is not readable")]
    Unreadable,
    #[error("the webhook signing key could not be made or used")]
    Crypto,
}

/// What a receiver checks a signature with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct PublicKey {
    /// Its RFC 7638 thumbprint. Each signature names it.
    pub kid: String,
    pub jwk: Jwk,
    pub pem: String,
}

/// The public key as RFC 7517 writes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Jwk {
    pub kty: String,
    pub crv: String,
    pub x: String,
    pub y: String,
    pub kid: String,
    pub alg: String,
    #[serde(rename = "use")]
    pub usage: String,
}

/// The protected header of a signature.
#[derive(Serialize)]
struct Protected<'a> {
    alg: &'a str,
    kid: &'a str,
    /// Unix seconds.
    iat: i64,
    url: &'a str,
}

impl WebhookKey {
    /// A new key, as its Secret keeps it.
    pub fn generate() -> Result<Plaintext, KeyError> {
        let made =
            EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &SystemRandom::new())
                .map_err(|_| KeyError::Crypto)?;
        Ok(Plaintext::new(URL_SAFE_NO_PAD.encode(made.as_ref())))
    }

    pub fn read(kept: &Plaintext) -> Result<Self, KeyError> {
        let bytes = (URL_SAFE_NO_PAD.decode(kept.expose())).map_err(|_| KeyError::Unreadable)?;
        EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &bytes)
            .map(Self)
            .map_err(|_| KeyError::Unreadable)
    }

    pub fn public(&self) -> Result<PublicKey, KeyError> {
        let key = self.0.public_key();
        // 0x04, then x and y of 32 bytes each.
        let point = key.as_ref().get(1..).unwrap_or_default();
        let (x, y) = point.split_at_checked(32).ok_or(KeyError::Crypto)?;
        let (x, y) = (URL_SAFE_NO_PAD.encode(x), URL_SAFE_NO_PAD.encode(y));
        let der: PublicKeyX509Der<'_> = key.as_der().map_err(|_| KeyError::Crypto)?;
        let kid = thumbprint(&x, &y);
        Ok(PublicKey {
            jwk: Jwk {
                kty: "EC".to_owned(),
                crv: "P-256".to_owned(),
                x,
                y,
                kid: kid.clone(),
                alg: "ES256".to_owned(),
                usage: "sig".to_owned(),
            },
            kid,
            pem: pem(der.as_ref()),
        })
    }

    /// A compact JWS (RFC 7515) over `body` with its payload left out (Appendix F): the body
    /// is the payload.
    pub fn sign(&self, url: &str, at: i64, body: &str) -> Result<String, KeyError> {
        let kid = self.public()?.kid;
        let protected = Protected {
            alg: "ES256",
            kid: &kid,
            iat: at,
            url,
        };
        let protected = serde_json::to_vec(&protected).map_err(|_| KeyError::Crypto)?;
        let protected = URL_SAFE_NO_PAD.encode(protected);
        let signed = format!("{protected}.{}", URL_SAFE_NO_PAD.encode(body));
        let signature =
            (self.0.sign(&SystemRandom::new(), signed.as_bytes())).map_err(|_| KeyError::Crypto)?;
        Ok(format!(
            "{protected}..{}",
            URL_SAFE_NO_PAD.encode(signature)
        ))
    }
}

/// RFC 7638: the required members in the order of their names, with no space.
fn thumbprint(x: &str, y: &str) -> String {
    let members = format!(r#"{{"crv":"P-256","kty":"EC","x":"{x}","y":"{y}"}}"#);
    URL_SAFE_NO_PAD.encode(digest(&SHA256, members.as_bytes()))
}

fn pem(der: &[u8]) -> String {
    let mut pem = String::from("-----BEGIN PUBLIC KEY-----\n");
    for (at, c) in STANDARD.encode(der).chars().enumerate() {
        if at > 0 && at % 64 == 0 {
            pem.push('\n');
        }
        pem.push(c);
    }
    pem.push_str("\n-----END PUBLIC KEY-----\n");
    pem
}
