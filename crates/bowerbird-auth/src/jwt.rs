//! A signed JWT another service made, and the public keys that check it. Each key fixes the one
//! algorithm it checks: the token never chooses how it is checked.

use aws_lc_rs::signature::{
    ECDSA_P256_SHA256_FIXED, RSA_PKCS1_2048_8192_SHA256, RsaPublicKeyComponents, UnparsedPublicKey,
};
use bowerbird_secrets::Plaintext;
use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::value::from_base64url;

/// The parts of a compact JWT, decoded and not yet checked.
pub(crate) struct Jwt<'a> {
    header: Vec<u8>,
    payload: Vec<u8>,
    signed: &'a str,
    signature: Vec<u8>,
}

impl<'a> Jwt<'a> {
    pub(crate) fn split(token: &'a Plaintext) -> Result<Self, String> {
        let decode = |part: &str| from_base64url(part).map_err(|error| error.to_string());
        let (signed, signature) = token.expose().rsplit_once('.').ok_or("not a JWT")?;
        let (header, payload) = signed.split_once('.').ok_or("not a JWT")?;
        Ok(Self {
            header: decode(header)?,
            payload: decode(payload)?,
            signature: decode(signature)?,
            signed,
        })
    }

    pub(crate) fn header<T: DeserializeOwned>(&self) -> Result<T, String> {
        serde_json::from_slice(&self.header).map_err(|error| error.to_string())
    }

    /// The claims, once `key` checks the signature. `alg` is what the header says.
    pub(crate) fn claims<T: DeserializeOwned>(
        &self,
        alg: &str,
        key: &PublicKey,
    ) -> Result<T, String> {
        if alg != key.alg() {
            return Err(format!("signed with {alg}, not {}", key.alg()));
        }
        if !key.signed(self.signed.as_bytes(), &self.signature) {
            return Err("its signature is wrong".into());
        }
        serde_json::from_slice(&self.payload).map_err(|error| error.to_string())
    }
}

#[derive(Debug, Clone)]
pub(crate) enum PublicKey {
    Rsa {
        n: Vec<u8>,
        e: Vec<u8>,
    },
    /// Uncompressed: 4, then x and y.
    P256(Vec<u8>),
}

/// Everything before the point in a P-256 `SubjectPublicKeyInfo` (RFC 5480).
pub(crate) const P256_SPKI: [u8; 26] = [
    0x30, 0x59, 0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06, 0x08, 0x2a,
    0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07, 0x03, 0x42, 0x00,
];

impl PublicKey {
    pub(crate) fn alg(&self) -> &'static str {
        match self {
            Self::Rsa { .. } => "RS256",
            Self::P256(_) => "ES256",
        }
    }

    fn signed(&self, message: &[u8], signature: &[u8]) -> bool {
        match self {
            Self::Rsa { n, e } => RsaPublicKeyComponents { n, e }
                .verify(&RSA_PKCS1_2048_8192_SHA256, message, signature)
                .is_ok(),
            Self::P256(point) => UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, point)
                .verify(message, signature)
                .is_ok(),
        }
    }

    /// A PEM `PUBLIC KEY` on P-256.
    pub(crate) fn from_pem(pem: &str) -> Option<Self> {
        use base64::Engine as _;
        let body: String = (pem.lines().map(str::trim))
            .filter(|line| !line.starts_with("-----"))
            .collect();
        let der = base64::engine::general_purpose::STANDARD
            .decode(body)
            .ok()?;
        let point = der.strip_prefix(&P256_SPKI)?;
        (point.len() == 65 && point.first() == Some(&4)).then(|| Self::P256(point.to_vec()))
    }
}

#[derive(Debug, Deserialize)]
pub(crate) struct Jwks {
    pub(crate) keys: Vec<Jwk>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct Jwk {
    kty: String,
    pub(crate) kid: Option<String>,
    #[serde(rename = "use")]
    usage: Option<String>,
    n: Option<String>,
    e: Option<String>,
    crv: Option<String>,
    x: Option<String>,
    y: Option<String>,
}

impl Jwk {
    /// `None`: not for signatures, or of a kind Bowerbird does not check.
    pub(crate) fn key(&self) -> Option<PublicKey> {
        if self.usage.as_deref().is_some_and(|usage| usage != "sig") {
            return None;
        }
        let part = |text: &Option<String>| from_base64url(text.as_deref()?).ok();
        match (self.kty.as_str(), self.crv.as_deref()) {
            ("RSA", _) => Some(PublicKey::Rsa {
                n: without_leading_zeros(part(&self.n)?),
                e: without_leading_zeros(part(&self.e)?),
            }),
            ("EC", Some("P-256")) => {
                let (x, y) = (part(&self.x)?, part(&self.y)?);
                (x.len() == 32 && y.len() == 32)
                    .then(|| PublicKey::P256([&[4], &x[..], &y[..]].concat()))
            }
            _ => None,
        }
    }
}

/// A JWK's integers carry no leading zeros, but some encoders add one.
fn without_leading_zeros(bytes: Vec<u8>) -> Vec<u8> {
    bytes.into_iter().skip_while(|byte| *byte == 0).collect()
}

#[derive(Debug, Deserialize, serde::Serialize)]
#[serde(untagged)]
pub(crate) enum Audience {
    One(String),
    Many(Vec<String>),
}

impl Audience {
    pub(crate) fn is_many(&self) -> bool {
        matches!(self, Self::Many(audiences) if audiences.len() > 1)
    }

    pub(crate) fn contains(&self, wanted: &str) -> bool {
        match self {
            Self::One(audience) => audience == wanted,
            Self::Many(audiences) => audiences.iter().any(|audience| audience == wanted),
        }
    }
}
