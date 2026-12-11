//! A torrent's v1 info hash, which qBittorrent uses as its id. Its add call does not
//! return one, so Bowerbird works it out before adding.

use std::fmt::Write as _;

use bowerbird_core::plugin::ClientDownloadId;
use sha1::{Digest, Sha1};

/// Lowercase hex, as qBittorrent reports `hash`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct InfoHash(String);

impl InfoHash {
    fn from_bytes(bytes: &[u8]) -> Self {
        let mut hex = String::with_capacity(bytes.len() * 2);
        for byte in bytes {
            let _ = write!(hex, "{byte:02x}");
        }
        Self(hex)
    }

    /// From `xt=urn:btih:`, in hex or base32. `None` when the magnet has no v1 hash.
    pub(crate) fn from_magnet(magnet: &str) -> Option<Self> {
        let query = magnet.strip_prefix("magnet:?")?;
        for pair in query.split('&') {
            // `:` may arrive percent-encoded.
            let pair = pair.replace("%3A", ":").replace("%3a", ":");
            let Some(value) = pair.strip_prefix("xt=urn:btih:") else {
                continue;
            };
            if value.len() == 40 && value.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Some(Self(value.to_ascii_lowercase()));
            }
            if value.len() == 32 {
                return base32(value).map(|bytes| Self::from_bytes(&bytes));
            }
        }
        None
    }

    /// SHA-1 of the bencoded `info` dictionary, exactly as the file holds it. `None` for a
    /// v2-only torrent (no `pieces`): qBittorrent ids those by a truncated SHA-256 instead.
    pub(crate) fn from_torrent(torrent: &[u8]) -> Option<Self> {
        let info = dict_value(torrent, b"info")?;
        dict_value(info, b"pieces")?;
        Some(Self::from_bytes(&Sha1::digest(info)))
    }
}

impl From<InfoHash> for ClientDownloadId {
    fn from(hash: InfoHash) -> Self {
        ClientDownloadId::new(hash.0)
    }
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

    #[test]
    fn magnet_in_hex_or_base32() {
        let hex = format!("magnet:?dn=a&xt=urn:btih:{}&tr=x", HEX.to_uppercase());
        assert_eq!(InfoHash::from_magnet(&hex), Some(InfoHash(HEX.into())));
        let base32 = "magnet:?xt=urn:btih:AAAQEAYEAUDAOCAJBIFQYDIOB4IBCEQT";
        assert_eq!(InfoHash::from_magnet(base32), Some(InfoHash(HEX.into())));
        let encoded = format!("magnet:?xt=urn%3Abtih%3A{HEX}");
        assert_eq!(InfoHash::from_magnet(&encoded), Some(InfoHash(HEX.into())));
    }

    #[test]
    fn magnet_without_v1_hash() {
        assert_eq!(InfoHash::from_magnet("magnet:?xt=urn:btmh:1220abcd"), None);
        assert_eq!(InfoHash::from_magnet("https://example.org/a.torrent"), None);
    }

    #[test]
    fn torrent_hashes_the_info_bytes_as_written() {
        let mut info = b"d6:lengthi12e4:name5:a.mkv12:piece lengthi16384e6:pieces20:".to_vec();
        info.extend_from_slice(&[0; 20]);
        info.push(b'e');
        let mut torrent = b"d8:announce14:http://t.local7:comment3:hi!4:info".to_vec();
        torrent.extend_from_slice(&info);
        torrent.extend_from_slice(b"3:zzzli1eee");
        let hash = InfoHash::from_torrent(&torrent).unwrap();
        // Computed independently with Python's hashlib over `info`.
        assert_eq!(hash.0, "1a3c30ac00d8304cde81bb6bdc5679b22ccfd8c8");
    }

    #[test]
    fn rejects_broken_or_hostile_torrents() {
        assert_eq!(InfoHash::from_torrent(b"<html>not a torrent</html>"), None);
        assert_eq!(InfoHash::from_torrent(b"d4:infod4:name"), None);
        assert_eq!(
            InfoHash::from_torrent(b"d4:info99999999999999999999999:x"),
            None
        );
        let v2_only = b"d4:infod12:meta versioni2e4:name5:a.mkvee";
        assert_eq!(InfoHash::from_torrent(v2_only), None);
        let deep = format!("d4:info{}", "l".repeat(10_000));
        assert_eq!(InfoHash::from_torrent(deep.as_bytes()), None);
    }
}
