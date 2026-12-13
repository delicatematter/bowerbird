//! `X-Bowerbird-Signature: sha256=<hex>`, the HMAC-SHA256 of the raw body under a shared
//! secret. Webhook sinks send it; `verify` is the receiver's check.

use std::fmt::Write as _;

use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;

pub const HEADER: &str = "x-bowerbird-signature";
/// Names the Event an outbound Webhook sink POST carries.
pub const EVENT_HEADER: &str = "x-bowerbird-event";
const PREFIX: &str = "sha256=";

pub fn sign(secret: &str, body: &[u8]) -> String {
    let digest = mac(secret).chain_update(body).finalize().into_bytes();
    let mut signature = String::with_capacity(PREFIX.len() + digest.len() * 2);
    signature.push_str(PREFIX);
    for byte in digest {
        let _ = write!(signature, "{byte:02x}");
    }
    signature
}

/// Constant-time, so response timing does not leak how much of a guess was right.
pub fn verify(secret: &str, body: &[u8], signature: &str) -> bool {
    let Some(digest) = signature.strip_prefix(PREFIX).and_then(decode_hex) else {
        return false;
    };
    mac(secret).chain_update(body).verify_slice(&digest).is_ok()
}

#[allow(
    clippy::expect_used,
    reason = "HMAC takes a key of any length; only fixed-key MACs reject one"
)]
fn mac(secret: &str) -> Hmac<Sha256> {
    Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("HMAC accepts any key length")
}

fn decode_hex(hex: &str) -> Option<Vec<u8>> {
    if !hex.len().is_multiple_of(2) {
        return None;
    }
    let mut bytes = Vec::with_capacity(hex.len() / 2);
    for pair in hex.as_bytes().chunks(2) {
        let pair = std::str::from_utf8(pair).ok()?;
        bytes.push(u8::from_str_radix(pair, 16).ok()?);
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_a_known_vector() {
        // RFC 4231 test case 2.
        assert_eq!(
            sign("Jefe", b"what do ya want for nothing?"),
            "sha256=5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
    }

    #[test]
    fn verifies_only_the_right_secret_and_body() {
        let signature = sign("s3cret", b"{}");
        assert!(verify("s3cret", b"{}", &signature), "own signature");
        assert!(!verify("other", b"{}", &signature), "wrong secret");
        assert!(!verify("s3cret", b"{ }", &signature), "changed body");
        assert!(!verify("s3cret", b"{}", "sha256=zz"), "not hex");
        assert!(
            !verify("s3cret", b"{}", signature.trim_start_matches(PREFIX)),
            "no prefix"
        );
    }
}
