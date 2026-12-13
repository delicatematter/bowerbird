//! The id qBittorrent gives a torrent, which its 5.0 and 5.1 add call does not answer
//! with, so Bowerbird works it out before adding. A v1 torrent's id is its info hash. A
//! v2 or hybrid torrent's is its SHA-256 info hash cut to 20 bytes (libtorrent's
//! `get_best`), and `torrents/info?hashes=` finds it by nothing else: seen on 5.3.1, #457.

use bowerbird_core::InfoHash;
use bowerbird_core::plugin::ClientDownloadId;
use sha1::{Digest, Sha1};
use sha2::Sha256;

/// From `xt=urn:btmh:1220…` (v2) before `xt=urn:btih:` (v1, hex or base32), as a hybrid
/// magnet carries both. `None` when it has neither.
pub(crate) fn from_magnet(magnet: &str) -> Option<ClientDownloadId> {
    let query = magnet.strip_prefix("magnet:?")?;
    // `:` may arrive percent-encoded.
    let topics: Vec<String> = query
        .split('&')
        .map(|pair| pair.replace("%3A", ":").replace("%3a", ":"))
        .collect();
    // `1220` is a sha2-256 multihash, the only kind a v2 torrent has.
    let v2 = topics.iter().find_map(|pair| {
        let hex = pair.strip_prefix("xt=urn:btmh:1220")?;
        let rest = hex.get(40..)?;
        if rest.len() != 24 || !rest.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        hex[..40].parse::<InfoHash>().ok().map(Into::into)
    });
    v2.or_else(|| {
        topics.iter().find_map(|pair| {
            let value = pair.strip_prefix("xt=urn:btih:")?;
            if let Ok(hash) = value.parse::<InfoHash>() {
                return Some(hash.into());
            }
            if value.len() != 32 {
                return None;
            }
            let bytes = <[u8; 20]>::try_from(base32(value)?.as_slice()).ok()?;
            Some(InfoHash::from(bytes).into())
        })
    })
}

/// Hashes the bencoded `info` dictionary exactly as the file holds it.
pub(crate) fn from_torrent(torrent: &[u8]) -> Option<ClientDownloadId> {
    let info = dict_value(torrent, b"info")?;
    if dict_value(info, b"meta version") == Some(b"i2e") {
        let id: [u8; 20] = Sha256::digest(info)[..20].try_into().ok()?;
        return Some(InfoHash::from(id).into());
    }
    dict_value(info, b"pieces")?;
    Some(InfoHash::from(<[u8; 20]>::from(Sha1::digest(info))).into())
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

/// Deep enough for any real torrent, shallow enough that a hostile file cannot overflow
/// the stack.
const MAX_DEPTH: usize = 32;

/// The raw bytes of `wanted`'s value in the dictionary `dict`.
fn dict_value<'a>(dict: &'a [u8], wanted: &[u8]) -> Option<&'a [u8]> {
    if dict.first() != Some(&b'd') {
        return None;
    }
    let mut at = 1;
    while dict.get(at) != Some(&b'e') {
        let (key, value_start) = string(dict, at)?;
        let value_end = skip(dict, value_start, 0)?;
        if key == wanted {
            return dict.get(value_start..value_end);
        }
        at = value_end;
    }
    None
}

/// A byte string at `at`: its contents and the index after it.
fn string(data: &[u8], at: usize) -> Option<(&[u8], usize)> {
    let colon = at + data.get(at..)?.iter().position(|&b| b == b':')?;
    let len: usize = std::str::from_utf8(&data[at..colon]).ok()?.parse().ok()?;
    let end = colon.checked_add(1)?.checked_add(len)?;
    Some((data.get(colon + 1..end)?, end))
}

/// The index after the value at `at`.
fn skip(data: &[u8], at: usize, depth: usize) -> Option<usize> {
    if depth > MAX_DEPTH {
        return None;
    }
    match data.get(at)? {
        b'i' => Some(at + data.get(at..)?.iter().position(|&b| b == b'e')? + 1),
        b'l' | b'd' => {
            let mut next = at + 1;
            while *data.get(next)? != b'e' {
                next = skip(data, next, depth + 1)?;
            }
            Some(next + 1)
        }
        b'0'..=b'9' => string(data, at).map(|(_, end)| end),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEX: &str = "000102030405060708090a0b0c0d0e0f10111213";

    fn id(hex: &str) -> Option<ClientDownloadId> {
        Some(ClientDownloadId::new(hex))
    }

    /// `hybrid.torrent`, the `hash` qBittorrent 5.3.1 listed it under, and its v1 hash,
    /// which `torrents/info?hashes=` did not find it by.
    const HYBRID_ID: &str = "602f7198cfee101a40796987732d1c833e1118c3";
    const HYBRID_V2: &str = "602f7198cfee101a40796987732d1c833e1118c3f05ec6cfbfb073eae733741d";
    const HYBRID_V1: &str = "47e8a054d3445a93326b108bc638bd214459bee6";

    fn recorded(name: &str) -> Vec<u8> {
        let path = format!(
            "{}/tests/fixtures/recorded-5.3.1/{name}",
            env!("CARGO_MANIFEST_DIR")
        );
        std::fs::read(path).unwrap()
    }

    #[test]
    fn magnet_in_hex_or_base32() {
        let hex = format!("magnet:?dn=a&xt=urn:btih:{}&tr=x", HEX.to_uppercase());
        assert_eq!(from_magnet(&hex), id(HEX));
        let base32 = "magnet:?xt=urn:btih:AAAQEAYEAUDAOCAJBIFQYDIOB4IBCEQT";
        assert_eq!(from_magnet(base32), id(HEX));
        let encoded = format!("magnet:?xt=urn%3Abtih%3A{HEX}");
        assert_eq!(from_magnet(&encoded), id(HEX));
    }

    #[test]
    fn a_hybrid_magnet_is_known_by_its_v2_hash() {
        let hybrid = format!("magnet:?xt=urn:btih:{HYBRID_V1}&xt=urn:btmh:1220{HYBRID_V2}");
        assert_eq!(from_magnet(&hybrid), id(HYBRID_ID));
        let v2_only = format!("magnet:?xt=urn:btmh:1220{}", HYBRID_V2.to_uppercase());
        assert_eq!(from_magnet(&v2_only), id(HYBRID_ID));
    }

    #[test]
    fn magnet_without_a_whole_hash() {
        assert_eq!(from_magnet("magnet:?xt=urn:btmh:1220abcd"), None);
        assert_eq!(from_magnet("https://example.org/a.torrent"), None);
    }

    #[test]
    fn a_hybrid_torrent_is_known_by_its_truncated_v2_hash() {
        let listed: serde_json::Value =
            serde_json::from_slice(&recorded("torrents_info_hybrid.json")).unwrap();
        assert_eq!(listed[0]["hash"], HYBRID_ID, "the id qBittorrent lists");
        assert_eq!(from_torrent(&recorded("hybrid.torrent")), id(HYBRID_ID));
    }

    #[test]
    fn a_v2_only_torrent_is_known_by_its_truncated_v2_hash() {
        let info = b"d12:meta versioni2e4:name5:a.mkv12:piece lengthi16384ee";
        let mut torrent = b"d4:info".to_vec();
        torrent.extend_from_slice(info);
        torrent.push(b'e');
        let full = Sha256::digest(info);
        let expected: String = full[..20].iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(from_torrent(&torrent), id(&expected));
    }

    #[test]
    fn torrent_hashes_the_info_bytes_as_written() {
        let mut info = b"d6:lengthi12e4:name5:a.mkv12:piece lengthi16384e6:pieces20:".to_vec();
        info.extend_from_slice(&[0; 20]);
        info.push(b'e');
        let mut torrent = b"d8:announce14:http://t.local7:comment3:hi!4:info".to_vec();
        torrent.extend_from_slice(&info);
        torrent.extend_from_slice(b"3:zzzli1eee");
        let hash = from_torrent(&torrent).unwrap();
        // Computed independently with Python's hashlib over `info`.
        assert_eq!(hash.as_str(), "1a3c30ac00d8304cde81bb6bdc5679b22ccfd8c8");
    }

    #[test]
    fn rejects_broken_or_hostile_torrents() {
        assert_eq!(from_torrent(b"<html>not a torrent</html>"), None);
        assert_eq!(from_torrent(b"d4:infod4:name"), None);
        assert_eq!(from_torrent(b"d4:info99999999999999999999999:x"), None);
        let v1_without_pieces = b"d4:infod4:name5:a.mkvee";
        assert_eq!(from_torrent(v1_without_pieces), None);
        let deep = format!("d4:info{}", "l".repeat(10_000));
        assert_eq!(from_torrent(deep.as_bytes()), None);
    }
}
