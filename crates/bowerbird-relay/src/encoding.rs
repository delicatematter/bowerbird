//! Gzip bodies are stored as the upstream sent them. They are unpacked only to check them
//! for a key, and for a client that does not take gzip.

use std::io::Read as _;

use hyper::body::Bytes;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unpack {
    Damaged,
    TooLarge,
}

/// The unpacked body. Every member is read: a single-member decoder stops at the first and
/// ignores the rest, which would leave later members unchecked for a key.
pub async fn gunzip(body: Bytes, max: u64) -> Result<Bytes, Unpack> {
    tokio::task::spawn_blocking(move || {
        let mut out = Vec::new();
        flate2::read::MultiGzDecoder::new(body.as_ref())
            .take(max.saturating_add(1))
            .read_to_end(&mut out)
            .map_err(|_| Unpack::Damaged)?;
        if u64::try_from(out.len()).map_or(true, |n| n > max) {
            return Err(Unpack::TooLarge);
        }
        Ok(Bytes::from(out))
    })
    .await
    .unwrap_or(Err(Unpack::Damaged))
}

/// Whether an `Accept-Encoding` header takes gzip: listed, or `*`, and not with `q=0`.
pub fn accepts_gzip(header: Option<&str>) -> bool {
    let mut star = false;
    for item in header.unwrap_or_default().split(',') {
        let mut parts = item.split(';');
        let name = parts.next().unwrap_or_default().trim();
        let refused = parts.any(|p| {
            p.trim()
                .strip_prefix("q=")
                .and_then(|q| q.trim().parse::<f64>().ok())
                .is_some_and(|q| q <= 0.0)
        });
        if name.eq_ignore_ascii_case("gzip") {
            return !refused;
        }
        if name == "*" {
            star = !refused;
        }
    }
    star
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gzip_is_taken_when_listed_or_starred_and_not_refused() {
        assert!(accepts_gzip(Some("gzip")), "listed");
        assert!(accepts_gzip(Some("br, GZIP;q=0.5")), "listed with a weight");
        assert!(accepts_gzip(Some("*")), "any");
        assert!(!accepts_gzip(Some("gzip;q=0, *")), "refused by name");
        assert!(!accepts_gzip(Some("identity")), "not listed");
        assert!(!accepts_gzip(None), "no header");
    }
}
