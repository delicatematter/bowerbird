//! What a magnet link says of the torrent it names.

use std::collections::BTreeSet;

use url::form_urlencoded;

use crate::InfoHash;

/// Whether a magnet names more than one v1 torrent, in any spelling a client may read
/// (`xt.1=`, `XT=`, percent-encoded): which one the client takes is not known before the add.
pub fn names_two(magnet: &str) -> bool {
    let query = magnet.split_once('?').map_or("", |(_, query)| query);
    let query = query.replace(';', "&");
    let hashes: BTreeSet<String> = form_urlencoded::parse(query.as_bytes())
        .filter_map(|(name, value)| {
            let name = name.to_ascii_lowercase();
            if name != "xt" && !name.starts_with("xt.") {
                return None;
            }
            let value = value.trim().to_ascii_lowercase();
            let hash = value.strip_prefix("urn:btih:")?;
            Some(v1_hash(hash).map_or_else(|| hash.to_owned(), String::from))
        })
        .collect();
    hashes.len() > 1
}

/// The v1 info hash `value` spells, in hex or base32.
pub fn v1_hash(value: &str) -> Option<InfoHash> {
    if let Ok(hash) = value.parse::<InfoHash>() {
        return Some(hash);
    }
    if value.len() != 32 {
        return None;
    }
    let bytes = <[u8; 20]>::try_from(base32(value)?.as_slice()).ok()?;
    Some(InfoHash::from(bytes))
}

/// RFC 4648 base32, upper or lower case, no padding: 32 characters to 20 bytes.
fn base32(text: &str) -> Option<Vec<u8>> {
    let mut bytes = Vec::with_capacity(text.len() * 5 / 8);
    let mut buffer: u64 = 0;
    let mut bits = 0;
    for c in text.bytes() {
        let value = match c.to_ascii_uppercase() {
            c @ b'A'..=b'Z' => c - b'A',
            c @ b'2'..=b'7' => c - b'2' + 26,
            _ => return None,
        };
        buffer = (buffer << 5) | u64::from(value);
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            bytes.push((buffer >> bits) as u8);
        }
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEX: &str = "000102030405060708090a0b0c0d0e0f10111213";
    const OTHER: &str = "47e8a054d3445a93326b108bc638bd214459bee6";
    const V2: &str = "602f7198cfee101a40796987732d1c833e1118c3f05ec6cfbfb073eae733741d";

    #[test]
    fn a_magnet_names_one_v1_hash() {
        let one = format!("magnet:?xt=urn:btih:{HEX}");
        for (rest, two) in [
            (String::new(), false),
            (format!("&dn=xt=urn:btih:{OTHER}"), false),
            (format!("&xt=urn:btih:{}", HEX.to_uppercase()), false),
            (
                "&xt.2=urn:btih:AAAQEAYEAUDAOCAJBIFQYDIOB4IBCEQT".into(),
                false,
            ),
            (format!("&xt=urn:btmh:1220{V2}"), false),
            (format!("&xt=urn:btih:{OTHER}"), true),
            (format!("&xt.1=urn:btih:{OTHER}"), true),
            (format!("&XT=URN:BTIH:{OTHER}"), true),
            (format!(";xt=urn:btih:{OTHER}"), true),
            (format!("&%78t=urn%3Abt%69h%3a{OTHER}"), true),
        ] {
            assert_eq!(names_two(&format!("{one}{rest}")), two, "{rest}");
        }
    }
}
